//! The debugger in the app (ADR 0021 decision 7): the breakpoints, the one debug session,
//! and the Debug tab of the bottom panel. The protocol is in [`crate::dap`].

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use egui::{Align, Key, Layout, Rect, RichText, ScrollArea, TextEdit, Ui, UiBuilder, pos2, vec2};

use crate::dap::{Adapter, Event, Session, State, Target};
use crate::output::{self, BottomTabs, HEADER_H};
use crate::paint::{self, PillKind, PillSize};
use crate::theme;

/// What the debugger asks of the app.
#[derive(Debug, PartialEq)]
pub enum DebugAction {
    /// Show this file at this 1-based line: where the program stopped, or a picked frame.
    Show(PathBuf, usize),
    Status(String, bool),
}

/// The most console lines kept.
const CONSOLE_MAX: usize = 5_000;
/// How deep the variables tree opens.
const MAX_DEPTH: usize = 12;

/// Whether two paths name one file: adapters spell a path their own way (a lower-case drive
/// letter, `/` for `\`).
pub fn same_file(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let s = p.to_string_lossy().replace('\\', "/");
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    norm(a) == norm(b)
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .unwrap_or(p.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// `.atomacode/launch.toml`: what Start debugging starts, for a folder AtomaCode can't work
/// it out for.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Launch {
    /// The program to debug, from the folder: an executable, or a `.py` file.
    program: String,
    #[serde(default)]
    args: Vec<String>,
    /// The folder it runs in, from the folder; the folder itself when left out.
    cwd: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    /// A task to run first, by name; the session starts when it ends well.
    build: Option<String>,
    /// `lldb-dap`, `gdb` or `debugpy`; the first one found when left out.
    adapter: Option<String>,
}

/// `.atomacode/launch.toml` for `root`.
pub fn launch_file(root: &Path) -> PathBuf {
    root.join(".atomacode").join("launch.toml")
}

/// What to debug, the task to run first, and the adapter the folder asks for.
pub type Plan = (Target, Option<String>, Option<Adapter>);

/// What Start debugging starts (ADR 0021 decision 7), in this order:
/// 1. what the folder's `.atomacode/launch.toml` says;
/// 2. the open file, when it is Python;
/// 3. a Cargo package's own program, built first with the detected `cargo build` task.
pub fn plan(root: Option<&Path>, active: Option<&Path>) -> Result<Plan, String> {
    let is_python = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("py"));
    if let Some(root) = root
        && let Ok(text) = std::fs::read_to_string(launch_file(root))
    {
        let file = launch_file(root);
        let l: Launch =
            toml::from_str(&text).map_err(|e| format!("{}: {}", file.display(), e.message()))?;
        let adapter = match l.adapter.as_deref() {
            None => None,
            Some("lldb-dap") => Some(Adapter::LldbDap),
            Some("gdb") => Some(Adapter::Gdb),
            Some("debugpy") => Some(Adapter::Debugpy),
            Some(other) => {
                return Err(format!(
                    "{}: no adapter {other} (lldb-dap, gdb or debugpy)",
                    file.display()
                ));
            }
        };
        let program = root.join(&l.program);
        let target = Target {
            python: is_python(&program),
            program: with_exe(program),
            args: l.args,
            cwd: root.join(l.cwd.as_deref().unwrap_or(".")),
            env: l.env,
        };
        return Ok((target, l.build, adapter));
    }
    if let Some(file) = active.filter(|f| is_python(f)) {
        let cwd = root.or(file.parent()).unwrap_or(Path::new("."));
        let target = Target {
            program: file.to_path_buf(),
            cwd: cwd.to_path_buf(),
            python: true,
            ..Default::default()
        };
        return Ok((target, None, None));
    }
    let package = root.and_then(|r| {
        let manifest = std::fs::read_to_string(r.join("Cargo.toml")).ok()?;
        let t = toml::from_str::<toml::Table>(&manifest).ok()?;
        let name = t.get("package")?.get("name")?.as_str()?.to_owned();
        Some((r, name))
    });
    if let Some((root, name)) = package {
        let target = Target {
            program: with_exe(root.join("target").join("debug").join(name)),
            cwd: root.to_path_buf(),
            ..Default::default()
        };
        return Ok((target, Some("cargo build".to_owned()), None));
    }
    Err(
        "Atoma Code doesn't know what to debug here. Open a Python file, or name the program in .atomacode/launch.toml."
            .to_owned(),
    )
}

/// `program`, with `.exe` on Windows when it has no ending of its own.
fn with_exe(program: PathBuf) -> PathBuf {
    if cfg!(windows) && program.extension().is_none() {
        program.with_extension("exe")
    } else {
        program
    }
}

#[derive(Default)]
pub struct Debugger {
    /// The 0-based lines with a breakpoint, by file.
    breakpoints: BTreeMap<PathBuf, BTreeSet<usize>>,
    session: Option<Session>,
    /// What is being debugged, for the tab's header.
    label: String,
    /// The Debug tab's console: each line, and whether it is an error.
    console: Vec<(String, bool)>,
    input: String,
    /// The variables with parts that are open, by reference.
    open: HashSet<i64>,
    /// `Stop` was asked once: a second one closes the debugger without waiting for it.
    stopping: bool,
}

impl Debugger {
    /// Sets or clears the breakpoint on the 0-based `line` of `path`. A session is told.
    pub fn toggle(&mut self, path: &Path, line: usize) {
        let lines = self.breakpoints.entry(path.to_path_buf()).or_default();
        if !lines.remove(&line) {
            lines.insert(line);
        }
        let list: Vec<usize> = lines.iter().map(|l| l + 1).collect();
        if lines.is_empty() {
            self.breakpoints.remove(path);
        }
        if let Some(s) = &mut self.session {
            s.set_breakpoints(path, list);
        }
    }

    /// The 0-based breakpoint lines of `path`, in order.
    pub fn lines(&self, path: &Path) -> Vec<usize> {
        let lines = self.breakpoints.get(path);
        lines.map_or_else(Vec::new, |l| l.iter().copied().collect())
    }

    /// The 0-based line of `path` at which the shown frame is.
    pub fn stopped_at(&self, path: &Path) -> Option<usize> {
        let (p, line) = self.session.as_ref()?.place()?;
        same_file(p, path).then(|| line.saturating_sub(1))
    }

    /// A program is being debugged.
    pub fn running(&self) -> bool {
        self.session.as_ref().is_some_and(|s| !s.ended())
    }

    /// The program is stopped: stepping and `Continue` apply.
    pub fn stopped(&self) -> bool {
        let state = self.session.as_ref().map(|s| &s.state);
        matches!(state, Some(State::Stopped { .. }))
    }

    /// Starts debugging `target` with `adapter`, with the breakpoints set so far.
    pub fn start(
        &mut self,
        adapter: Adapter,
        target: Target,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let breakpoints = self.all_breakpoints();
        self.label = file_name(&target.program);
        self.reset();
        self.session = Some(Session::start(
            adapter,
            target,
            breakpoints,
            Some(ctx.clone()),
        )?);
        Ok(())
    }

    /// Every breakpoint as the protocol wants it: 1-based lines by file.
    fn all_breakpoints(&self) -> BTreeMap<PathBuf, Vec<usize>> {
        let one = |(p, l): (&PathBuf, &BTreeSet<usize>)| {
            (p.clone(), l.iter().map(|l| l + 1).collect::<Vec<_>>())
        };
        self.breakpoints.iter().map(one).collect()
    }

    fn reset(&mut self) {
        self.session = None;
        self.console.clear();
        self.open.clear();
        self.stopping = false;
    }

    /// Takes in what the debugger sent. Call once per frame.
    pub fn poll(&mut self) -> Vec<DebugAction> {
        let events = self.session.as_mut().map(Session::poll).unwrap_or_default();
        self.take(events)
    }

    fn take(&mut self, events: Vec<Event>) -> Vec<DebugAction> {
        let mut out = Vec::new();
        for e in events {
            match e {
                Event::Stopped => {
                    self.open.clear();
                    let place = self.session.as_ref().and_then(Session::place);
                    if let Some((p, line)) = place {
                        out.push(DebugAction::Show(p.to_path_buf(), line));
                    }
                }
                Event::Resumed => {}
                Event::Output(text, error) => self.print(&text, error),
                Event::Ended(code) => {
                    let how = match code {
                        Some(c) => format!("The program ended with code {c}."),
                        None => "The program ended.".to_owned(),
                    };
                    self.print(&format!("{how}\n"), false);
                    out.push(DebugAction::Status(how, code.is_some_and(|c| c != 0)));
                }
                Event::Failed(why) => {
                    self.print(&format!("{why}\n"), true);
                    out.push(DebugAction::Status(why, true));
                }
            }
        }
        out
    }

    /// Adds `text` to the console, a line per row. Text that doesn't end a line is joined by
    /// what comes next.
    fn print(&mut self, text: &str, error: bool) {
        for part in text.split_inclusive('\n') {
            match self.console.last_mut() {
                Some((last, e)) if !last.ends_with('\n') && *e == error => last.push_str(part),
                _ => self.console.push((part.to_owned(), error)),
            }
        }
        if self.console.len() > CONSOLE_MAX {
            let cut = self.console.len() - CONSOLE_MAX;
            self.console.drain(..cut);
        }
    }

    fn step(&mut self, how: fn(&mut Session) -> Vec<Event>) -> Vec<DebugAction> {
        let events = self.session.as_mut().map(how).unwrap_or_default();
        self.take(events)
    }

    pub fn resume(&mut self) -> Vec<DebugAction> {
        self.step(Session::resume)
    }

    pub fn step_over(&mut self) -> Vec<DebugAction> {
        self.step(Session::step_over)
    }

    pub fn step_in(&mut self) -> Vec<DebugAction> {
        self.step(Session::step_in)
    }

    pub fn step_out(&mut self) -> Vec<DebugAction> {
        self.step(Session::step_out)
    }

    pub fn pause(&mut self) {
        if let Some(s) = &mut self.session {
            s.pause();
        }
    }

    /// Ends the program. Asked again before the debugger answered, it closes the debugger,
    /// and its processes with it.
    pub fn stop(&mut self) {
        if !self.running() {
            return;
        }
        if std::mem::replace(&mut self.stopping, true) {
            self.session = None;
            self.print("The debugger was closed.\n", false);
        } else if let Some(s) = &mut self.session {
            s.stop();
        }
    }

    /// The Debug tab: the state and the controls in the header, then the call stack, the
    /// variables and the console.
    pub fn ui(&mut self, ui: &mut Ui, tabs: &mut BottomTabs) -> Vec<DebugAction> {
        let mut out = Vec::new();
        let rect = ui.max_rect();
        let painter = ui.painter().clone();
        output::sheet(&painter, rect);
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_H));
        let x = output::bottom_tabs(ui, header, tabs) + 8.0;

        let state = match self.session.as_ref().map(|s| &s.state) {
            None => "Nothing is being debugged".to_owned(),
            Some(State::Starting) => format!("Starting {}", self.label),
            Some(State::Running) => format!("Running {}", self.label),
            Some(State::Stopped { reason, .. }) => format!("Stopped: {reason}"),
            Some(State::Ended { code: Some(c) }) => format!("{} ended with code {c}", self.label),
            Some(State::Ended { code: None }) => format!("{} ended", self.label),
        };
        let (running, stopped) = (self.running(), self.stopped());
        let bar_rect = Rect::from_min_max(pos2(x, header.top()), header.max - vec2(12.0, 0.0));
        let mut bar = ui.new_child(
            UiBuilder::new()
                .max_rect(bar_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let small = theme::ui_font(theme::SMALL);
        bar.label(
            RichText::new(state)
                .font(small.clone())
                .color(theme::TEXT_SECONDARY()),
        );
        bar.add_space(8.0);
        let button = |bar: &mut Ui, label: &str, on: bool, tip: &str| {
            let kind = if on {
                PillKind::Outlined
            } else {
                PillKind::Disabled
            };
            let r = paint::pill(bar, label, kind, PillSize::Inline).on_hover_text(tip);
            on && r.clicked()
        };
        let main = if stopped { "Continue" } else { "Pause" };
        if button(&mut bar, main, running, "F5 continues") {
            if stopped {
                out.extend(self.resume());
            } else {
                self.pause();
            }
        }
        if button(&mut bar, "Step over", stopped, "F10") {
            out.extend(self.step_over());
        }
        if button(&mut bar, "Step in", stopped, "F11") {
            out.extend(self.step_in());
        }
        if button(&mut bar, "Step out", stopped, "Shift+F11") {
            out.extend(self.step_out());
        }
        if button(&mut bar, "Stop", running, "Shift+F5") {
            self.stop();
        }

        let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max)
            .shrink2(vec2(12.0, 4.0));
        if self.session.is_none() {
            painter.text(
                body.center(),
                egui::Align2::CENTER_CENTER,
                "Start debugging with Ctrl+F5. F9 sets a breakpoint on the caret's line.",
                theme::ui_font(theme::BODY),
                theme::TEXT_SECONDARY(),
            );
            return out;
        }
        let (a, b) = (
            body.left() + body.width() * 0.26,
            body.left() + body.width() * 0.60,
        );
        let column =
            |l: f32, r: f32| Rect::from_min_max(pos2(l, body.top()), pos2(r - 10.0, body.bottom()));

        // The call stack: a click shows a frame's place and its variables.
        let mut pick = None;
        if let Some(s) = &self.session {
            let mut stack = ui.new_child(UiBuilder::new().max_rect(column(body.left(), a)));
            ScrollArea::vertical()
                .id_salt("debug-stack")
                .auto_shrink([false; 2])
                .show(&mut stack, |ui| {
                    paint::micro_label(ui, "Call stack", theme::TEXT_MUTED());
                    for (i, f) in s.frames.iter().enumerate() {
                        let place = f.path.as_ref().map_or_else(String::new, |p| {
                            format!("   {}:{}", file_name(p), f.line)
                        });
                        let text = RichText::new(format!("{}{place}", f.name)).font(small.clone());
                        if ui.selectable_label(i == s.frame, text).clicked() {
                            pick = Some(i);
                        }
                    }
                });
        }
        if let Some(i) = pick
            && let Some(s) = &mut self.session
        {
            s.select_frame(i);
            self.open.clear();
            if let Some((p, line)) = s.place() {
                out.push(DebugAction::Show(p.to_path_buf(), line));
            }
        }

        // The variables of the shown frame, a group per scope.
        let mut wanted: Vec<i64> = Vec::new();
        if let Some(s) = &self.session {
            let mut vars = ui.new_child(UiBuilder::new().max_rect(column(a, b)));
            ScrollArea::vertical()
                .id_salt("debug-variables")
                .auto_shrink([false; 2])
                .show(&mut vars, |ui| {
                    for scope in &s.scopes {
                        let known = s.variables.contains_key(&scope.reference);
                        let open = known || self.open.contains(&scope.reference);
                        let mark = if open { "⌄" } else { "›" };
                        let title = RichText::new(format!("{mark} {}", scope.name))
                            .font(theme::semibold(theme::SMALL))
                            .color(theme::TEXT_MUTED());
                        // A costly scope (registers, a big table) is fetched when opened.
                        if ui.selectable_label(false, title).clicked() && !known {
                            self.open.insert(scope.reference);
                            wanted.push(scope.reference);
                        }
                        if open {
                            variables_ui(ui, s, scope.reference, 1, &mut self.open, &mut wanted);
                        }
                    }
                });
        }
        if let Some(s) = &mut self.session {
            for reference in wanted {
                s.expand(reference);
            }
        }

        // The console: what the program printed, and expressions.
        let console = column(b, body.right() + 10.0);
        let field = Rect::from_min_max(pos2(console.left(), console.bottom() - 24.0), console.max);
        let lines = Rect::from_min_max(console.min, pos2(console.right(), field.top() - 4.0));
        let mut log = ui.new_child(UiBuilder::new().max_rect(lines));
        let mono = theme::mono(theme::code_size() - 1.0);
        ScrollArea::vertical()
            .id_salt("debug-console")
            .auto_shrink([false; 2])
            .stick_to_bottom(true)
            .show_rows(&mut log, 16.0, self.console.len(), |ui, range| {
                for (text, error) in &self.console[range] {
                    let colour = if *error {
                        theme::ERROR()
                    } else {
                        theme::TEXT_SECONDARY()
                    };
                    let line = RichText::new(text.trim_end_matches(['\r', '\n']))
                        .font(mono.clone())
                        .color(colour);
                    ui.add(egui::Label::new(line).truncate());
                }
            });
        let mut entry = ui.new_child(UiBuilder::new().max_rect(field));
        let hint = "Evaluate an expression";
        let edit = entry.add(
            TextEdit::singleline(&mut self.input)
                .hint_text(hint)
                .font(mono)
                .desired_width(f32::INFINITY),
        );
        paint::name_input(&edit, hint);
        if edit.lost_focus()
            && entry.input(|i| i.key_pressed(Key::Enter))
            && !self.input.trim().is_empty()
        {
            let expression = std::mem::take(&mut self.input);
            self.print(&format!("> {expression}\n"), false);
            match &mut self.session {
                Some(s) if !s.ended() => s.evaluate(&expression),
                _ => self.print("Nothing is being debugged.\n", true),
            }
            edit.request_focus();
        }
        out
    }
}

/// The variables under `reference`, indented by `depth`; a variable with parts opens on a
/// click, and its parts are asked for through `wanted`.
fn variables_ui(
    ui: &mut Ui,
    s: &Session,
    reference: i64,
    depth: usize,
    open: &mut HashSet<i64>,
    wanted: &mut Vec<i64>,
) {
    let small = theme::ui_font(theme::SMALL);
    let Some(list) = s.variables.get(&reference) else {
        ui.horizontal(|ui| {
            ui.add_space(depth as f32 * 12.0);
            ui.label(
                RichText::new("…")
                    .font(small.clone())
                    .color(theme::TEXT_MUTED()),
            );
        });
        return;
    };
    for v in list {
        let parts = v.reference > 0;
        let is_open = parts && open.contains(&v.reference);
        let mark = match (parts, is_open) {
            (false, _) => "  ",
            (true, true) => "⌄ ",
            (true, false) => "› ",
        };
        let kind = if v.kind.is_empty() {
            String::new()
        } else {
            format!("   {}", v.kind)
        };
        let mut job = egui::text::LayoutJob::default();
        let piece = |job: &mut egui::text::LayoutJob, text: &str, colour| {
            let format = egui::TextFormat::simple(small.clone(), colour);
            job.append(text, 0.0, format);
        };
        piece(
            &mut job,
            &format!("{mark}{}", v.name),
            theme::TEXT_SECONDARY(),
        );
        piece(&mut job, &format!(" = {}", v.value), theme::TEXT_PRIMARY());
        piece(&mut job, &kind, theme::TEXT_MUTED());
        let clicked = ui
            .horizontal(|ui| {
                ui.add_space(depth as f32 * 12.0);
                ui.selectable_label(false, job).clicked()
            })
            .inner;
        if clicked && parts {
            if is_open {
                open.remove(&v.reference);
            } else {
                open.insert(v.reference);
                wanted.push(v.reference);
            }
        }
        if is_open && depth < MAX_DEPTH {
            variables_ui(ui, s, v.reference, depth + 1, open, wanted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Start debugging starts: the folder's launch file, a Python file, a Cargo package.
    #[test]
    fn plans_what_to_debug() {
        let dir = std::env::temp_dir().join(format!("atomacode-debugplan-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".atomacode")).unwrap();
        let exe = |name: &str| {
            if cfg!(windows) {
                format!("{name}.exe")
            } else {
                name.to_owned()
            }
        };
        // Nothing known: say what to do.
        let e = plan(Some(&dir), Some(&dir.join("main.rs"))).unwrap_err();
        assert!(e.contains("launch.toml"), "{e}");
        assert!(plan(None, None).is_err());
        // The open Python file, in the folder; alone, in its own folder.
        let py = dir.join("tools").join("gen.PY");
        let (t, build, adapter) = plan(Some(&dir), Some(&py)).unwrap();
        assert!(t.python && t.program == py && t.cwd == dir);
        assert!(build.is_none() && adapter.is_none());
        let (t, _, _) = plan(None, Some(&py)).unwrap();
        assert_eq!(t.cwd, dir.join("tools"));
        // A Cargo package: its own program, after the detected build task.
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
        let (t, build, _) = plan(Some(&dir), Some(&dir.join("src/main.rs"))).unwrap();
        assert_eq!(t.program, dir.join("target").join("debug").join(exe("app")));
        assert_eq!(build.as_deref(), Some("cargo build"));
        assert!(!t.python);
        // The launch file wins over both.
        let launch = "program = 'build/tool'\nargs = ['--fast']\ncwd = 'run'\nbuild = 'make'\nadapter = 'gdb'\n[env]\nMODE = 'x'\n";
        std::fs::write(launch_file(&dir), launch).unwrap();
        let (t, build, adapter) = plan(Some(&dir), Some(&py)).unwrap();
        assert_eq!(t.program, dir.join("build").join(exe("tool")));
        assert_eq!(
            (t.args.as_slice(), t.cwd.clone()),
            (&["--fast".to_owned()][..], dir.join("run"))
        );
        assert_eq!(t.env["MODE"], "x");
        assert_eq!(
            (build.as_deref(), adapter),
            (Some("make"), Some(Adapter::Gdb))
        );
        // Its mistakes are named with the file.
        for (text, want) in [
            ("program = 'x'\nadapter = 'windbg'\n", "no adapter windbg"),
            ("args = []\n", "missing field"),
            ("program = 'x'\nnope = 1\n", "unknown field"),
        ] {
            std::fs::write(launch_file(&dir), text).unwrap();
            let e = plan(Some(&dir), None).unwrap_err();
            assert!(e.contains(want) && e.contains("launch.toml"), "{e}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The Debug tab draws in each of its states, and a stop shows its place: with no
    /// session, and with one stopped at a breakpoint (the fake adapter of `dap`).
    #[test]
    fn the_debug_tab_draws_each_state() {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let mut tabs = BottomTabs {
            selected: output::TAB_DEBUG,
            errors: 0,
        };
        let mut frame = |d: &mut Debugger| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 260.0))),
                ..Default::default()
            };
            let mut out = Vec::new();
            let mut drawn = ctx.run_ui(input, |ui| out = d.ui(ui, &mut tabs));
            drawn.textures_delta.clear();
            out
        };
        let mut d = Debugger::default();
        assert!(frame(&mut d).is_empty());

        let main = PathBuf::from("/work/main.py");
        d.toggle(&main, 2);
        let (session, _) = crate::dap::tests::fake_session(d.all_breakpoints());
        d.session = Some(session);
        d.label = "main.py".to_owned();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut actions = Vec::new();
        while !d.stopped() || actions.is_empty() {
            actions.extend(d.poll());
            frame(&mut d);
            assert!(std::time::Instant::now() < until, "never stopped");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // The stop asks the app to show the top frame's place, and marks its line.
        assert_eq!(actions, [DebugAction::Show(main.clone(), 3)]);
        assert_eq!(d.stopped_at(&main), Some(2));
        assert_eq!(d.stopped_at(Path::new("/work/other.py")), None);
        assert!(d.running() && d.console.iter().any(|(t, _)| t == "hello\n"));
        // With the stack, the scopes and the variables in: more frames, to draw them.
        for _ in 0..40 {
            d.poll();
            frame(&mut d);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let s = d.session.as_ref().unwrap();
        assert!(s.frames.len() == 3 && !s.variables.is_empty());
        // Stop asks the debugger to end; asked again, it closes the debugger.
        d.stop();
        d.stop();
        assert!(d.session.is_none() && !d.running());
        frame(&mut d);
    }

    #[test]
    fn breakpoints_toggle_and_the_console_joins_lines() {
        let mut d = Debugger::default();
        let (a, b) = (Path::new("/p/a.py"), Path::new("/p/b.py"));
        d.toggle(a, 4);
        d.toggle(a, 1);
        d.toggle(b, 0);
        assert_eq!(d.lines(a), [1, 4]);
        // The protocol's lines start at 1.
        let all = d.all_breakpoints();
        assert_eq!(all[a], [2, 5]);
        assert_eq!(all[b], [1]);
        d.toggle(a, 4);
        d.toggle(b, 0);
        assert_eq!(d.lines(a), [1]);
        assert!(d.lines(b).is_empty() && !d.all_breakpoints().contains_key(b));
        assert!(!d.running() && !d.stopped() && d.stopped_at(a).is_none());

        // Output arrives in pieces: a line is a row once its end came.
        d.print("hel", false);
        d.print("lo\nwor", false);
        d.print("oops\n", true);
        d.print("ld\n", false);
        let rows: Vec<(&str, bool)> = d.console.iter().map(|(t, e)| (t.as_str(), *e)).collect();
        assert_eq!(
            rows,
            [
                ("hello\n", false),
                ("wor", false),
                ("oops\n", true),
                ("ld\n", false)
            ]
        );
        // What ended and why reaches the status bar.
        let out = d.take(vec![Event::Ended(Some(3)), Event::Failed("no gdb".into())]);
        assert_eq!(
            out,
            [
                DebugAction::Status("The program ended with code 3.".into(), true),
                DebugAction::Status("no gdb".into(), true)
            ]
        );
        assert!(same_file(Path::new("C:\\p\\a.py"), Path::new("C:/p/a.py")));
        assert_eq!(
            same_file(Path::new("c:/p/A.py"), Path::new("C:/p/a.py")),
            cfg!(windows)
        );
    }
}
