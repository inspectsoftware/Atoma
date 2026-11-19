//! What the agent window does beyond one conversation (ADR 0025, after Claude Code+):
//! thread fields, fork and side chats, revert to a message, export, attachments, goals,
//! the to-do board and automations.

use super::*;
use crate::board::{Automation, Schedule, Todo};

/// Seconds since the Unix epoch.
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// How often automations are looked at.
const TICK: Duration = Duration::from_secs(20);

/// Keep going's next message (ADR 0025).
fn continue_prompt(goal: &str) -> String {
    format!(
        "Keep working toward the goal: {goal}\n\nWhen the goal is fully met, end your reply \
         with a line that says only {GOAL_MET}."
    )
}

/// Why an agent couldn't start, in a few words.
pub(super) fn why(e: &NotReady) -> String {
    match e {
        NotReady::NotInstalled => "the agent isn't installed".into(),
        NotReady::NoClaudeCli => "the Claude CLI isn't installed".into(),
        NotReady::NoNode => "it needs Node.js".into(),
        NotReady::Other(m) => m.clone(),
    }
}

/// Where a to-do is on the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Column {
    ToDo,
    Running,
    NeedsYou,
    Review,
    Done,
}

impl AgentPanel {
    /// Changes a thread's fields, live or kept in `path`, and writes them out.
    pub(super) fn edit_thread(
        &mut self,
        path: &Path,
        f: impl FnOnce(&mut Meta),
        out: &mut Vec<PanelEvent>,
    ) {
        let parked = self.parked.iter_mut().map(|p| &mut p.session);
        let live = self
            .session
            .iter_mut()
            .chain(parked)
            .find(|s| s.thread.file() == Some(path));
        let done = match live {
            Some(s) => {
                s.thread.edit_meta(f);
                s.thread.flush()
            }
            None => Thread::load(path).and_then(|(mut t, _)| {
                t.edit_meta(f);
                t.flush()
            }),
        };
        if let Err(e) = done {
            out.push(PanelEvent::Status(
                format!("Couldn't change the thread: {e}"),
                true,
            ));
        }
        self.refresh_threads();
    }

    /// A new thread with the shown one's items before `upto`, shown in its place (`Fork
    /// from here`, `Edit and resend`, `Side chat`).
    pub(super) fn fork(&mut self, upto: usize, side: bool, out: &mut Vec<PanelEvent>) {
        let dir = self.threads_dir();
        let Some(s) = &self.session else { return };
        if dir.is_none() {
            return;
        }
        let mut t = s.thread.fork(upto, dir.as_deref(), side);
        if let Err(e) = t.flush() {
            out.push(PanelEvent::Log(Level::Error, e));
        }
        self.park(out);
        self.current = t.meta.agent.clone();
        self.view = View {
            root: t.meta.folder.clone(),
            ..View::default()
        };
        self.session = Some(Session::new(t));
        self.not_ready = None;
        self.stopping = false;
        self.focus = true;
        self.refresh_threads();
        out.push(PanelEvent::Status(
            if side {
                "Side chat: ask away. The thread it came from is left as it is."
            } else {
                "Forked the thread"
            }
            .into(),
            false,
        ));
    }

    /// How many turns from user message `item` on changed files, and how many files.
    pub(super) fn changes_from(&self, item: usize) -> (usize, usize) {
        let Some(s) = &self.session else {
            return (0, 0);
        };
        let mut paths = HashSet::new();
        let mut turns = 0;
        for i in s.thread.items.iter().skip(item) {
            if let Item::Changes { files, .. } = i {
                let left: Vec<_> = files.iter().filter(|f| !f.rejected).collect();
                if !left.is_empty() {
                    turns += 1;
                    paths.extend(left.iter().map(|f| f.path.clone()));
                }
            }
        }
        (turns, paths.len())
    }

    /// `Revert to here`, confirmed: every turn from user message `item` on is put back,
    /// newest first, as `Restore all` does for each (ADR 0016). Files changed since are
    /// left, and the status says so.
    pub fn revert_to(&mut self, item: usize, editors: &mut Editors) -> Vec<PanelEvent> {
        let mut out = Vec::new();
        if self.running() {
            out.push(PanelEvent::Status("Stop the turn first".into(), true));
            self.note(&out);
            return out;
        }
        let at: Vec<usize> = self.session.as_ref().map_or_else(Vec::new, |s| {
            (item..s.thread.items.len())
                .rev()
                .filter(|&i| matches!(s.thread.items[i], Item::Changes { .. }))
                .collect()
        });
        let (mut turns, mut skipped) = (0, false);
        for i in at {
            let ev = self.reject(i, ALL_FILES, editors);
            for e in ev {
                match e {
                    PanelEvent::Status(_, error) => skipped |= error,
                    other => out.push(other),
                }
            }
            turns += 1;
        }
        let text = match (turns, skipped) {
            (1, false) => "Reverted 1 turn".to_owned(),
            (n, false) => format!("Reverted {n} turns"),
            (n, true) => format!(
                "Reverted {n} turns, but some files were left: they changed since, or aren't \
                 this thread's alone. See each Changes card."
            ),
        };
        out.push(PanelEvent::Status(text, skipped));
        self.note(&out);
        out
    }

    /// `Export…`: the shown thread as a Markdown file the user picks.
    pub(super) fn export(&mut self, out: &mut Vec<PanelEvent>) {
        let Some(s) = &self.session else { return };
        let name: String = thread_title(&s.thread.meta)
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == ' ' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export the thread")
            .set_file_name(format!("{}.md", name.trim()))
            .add_filter("Markdown", &["md"])
            .save_file()
        else {
            return;
        };
        out.push(
            match crate::files::write_atomic(&path, s.thread.markdown().as_bytes()) {
                Ok(()) => PanelEvent::Status(format!("Exported to {}", path.display()), false),
                Err(e) => PanelEvent::Status(format!("Couldn't export: {e}"), true),
            },
        );
    }

    /// `Attach…`: picked images go as images, other files as files (ADR 0025).
    pub(super) fn attach_files(&mut self, out: &mut Vec<PanelEvent>) {
        let mut dialog = rfd::FileDialog::new().set_title("Attach to the next message");
        if let Some(f) = &self.folder {
            dialog = dialog.set_directory(f);
        }
        let Some(paths) = dialog.pick_files() else {
            return;
        };
        let no_images = self
            .session
            .as_ref()
            .is_some_and(|s| s.is_live() && !s.info.image);
        for path in paths {
            if let Some(mime) = image_mime(&path) {
                if no_images {
                    out.push(PanelEvent::Status(
                        "This agent doesn't take images".into(),
                        true,
                    ));
                    continue;
                }
                self.add_image_file(&path, mime, out);
            } else if !self.files.contains(&path) {
                self.files.push(path);
            }
        }
    }

    pub(super) fn add_image_file(&mut self, path: &Path, mime: &str, out: &mut Vec<PanelEvent>) {
        match std::fs::read(path) {
            Ok(data) if data.len() <= IMAGE_MAX => self.images.push((
                path.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                mime.to_owned(),
                data,
            )),
            Ok(_) => out.push(PanelEvent::Status(
                format!("{} is over 8 MB", path.display()),
                true,
            )),
            Err(e) => out.push(PanelEvent::Status(
                format!("Couldn't read {}: {e}", path.display()),
                true,
            )),
        }
    }

    /// An image pasted into the composer (Ctrl+V), as a PNG.
    pub(super) fn paste_image(&mut self, image: &egui::ColorImage, out: &mut Vec<PanelEvent>) {
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.is_live() && !s.info.image)
        {
            out.push(PanelEvent::Status(
                "This agent doesn't take images".into(),
                true,
            ));
            return;
        }
        let [w, h] = image.size;
        let rgba: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
        let mut png = Vec::new();
        let encoded = image::RgbaImage::from_raw(w as u32, h as u32, rgba)
            .map(|img| img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png));
        match encoded {
            Some(Ok(())) if png.len() <= IMAGE_MAX => {
                let n = self.images.len() + 1;
                self.images
                    .push((format!("Pasted image {n}.png"), "image/png".into(), png));
            }
            Some(Ok(())) => out.push(PanelEvent::Status(
                "The pasted image is over 8 MB".into(),
                true,
            )),
            _ => out.push(PanelEvent::Status(
                "Couldn't read the pasted image".into(),
                true,
            )),
        }
    }

    /// What goes with the next message besides mentions and images: attached files,
    /// review comments, and a fork's conversation.
    pub(super) fn extra_attachments(&self) -> Vec<acp::Attachment> {
        let mut out: Vec<acp::Attachment> = self
            .files
            .iter()
            .map(|p| acp::Attachment::File(p.clone()))
            .collect();
        if !self.comments.is_empty() {
            let root = self.folder.clone().unwrap_or_default();
            let text = self
                .comments
                .iter()
                .map(|(p, line, c, code)| {
                    let rel = p.strip_prefix(&root).unwrap_or(p);
                    if code.is_empty() {
                        format!("{}:{line}: {c}", rel.display())
                    } else {
                        format!("{}:{line} `{code}`: {c}", rel.display())
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            out.push(acp::Attachment::Text {
                label: "Review comments on your changes (file:line `the line as it was`: comment)"
                    .into(),
                text,
            });
        }
        if let Some(text) = &self.page_text {
            out.push(acp::Attachment::Text {
                label: "The page open in my browser (its address, title and text, as JSON)".into(),
                text: text.clone(),
            });
        }
        if let Some(text) = &self.term_text {
            out.push(acp::Attachment::Text {
                label: "My terminal's screen".into(),
                text: text.clone(),
            });
        }
        if let Some(seed) = self
            .session
            .as_ref()
            .and_then(|s| s.thread.meta.seed.clone())
        {
            out.push(acp::Attachment::Text {
                label: "The conversation so far, from the thread this one continues".into(),
                text: seed,
            });
        }
        out
    }

    /// After a send: the extras went with it.
    pub(super) fn sent_extras(&mut self) {
        self.files.clear();
        self.comments.clear();
        self.term_text = None;
        self.page_text = None;
        if let Some(s) = &mut self.session {
            s.thread.edit_meta(|m| m.seed = None);
        }
    }

    /// Keep going (ADR 0025): a thread with a goal starts its next turn by itself when a
    /// turn ends well, until the agent says the goal is met, the user stops it, or
    /// [`MAX_CONTINUES`] turns ran in a row.
    pub(super) fn keep_going(
        continues: &mut HashMap<String, u32>,
        s: &mut Session,
        was_running: bool,
        out: &mut Vec<PanelEvent>,
    ) {
        if !was_running || s.thread.is_turn_running() || !s.is_live() {
            return;
        }
        let m = &s.thread.meta;
        let (Some(goal), true) = (m.goal.clone(), m.keep_going) else {
            return;
        };
        let id = m.id.clone();
        let items = &s.thread.items;
        let ended_well = matches!(
            items.last(),
            Some(Item::TurnEnd {
                stop: Some(StopReason::EndTurn),
                ..
            })
        );
        let met = items
            .iter()
            .rev()
            .take_while(|i| !matches!(i, Item::User { .. }))
            .any(|i| matches!(i, Item::Agent { text } if text.contains(GOAL_MET)));
        let n = continues.entry(id).or_insert(0);
        if met || !ended_well || waiting(s) {
            *n = 0;
            if met {
                s.thread.edit_meta(|m| m.keep_going = false);
                let title = thread_title(&s.thread.meta);
                out.push(PanelEvent::Status(format!("Goal met in “{title}”"), false));
            }
            return;
        }
        if *n >= MAX_CONTINUES {
            *n = 0;
            s.thread.edit_meta(|m| m.keep_going = false);
            out.push(PanelEvent::Status(
                format!("Keep going stopped after {MAX_CONTINUES} turns in a row"),
                true,
            ));
            return;
        }
        *n += 1;
        s.prompt_with(&continue_prompt(&goal), None, Vec::new());
    }

    /// Starts `s`'s agent if it isn't running: a new session, or the thread's own one again
    /// with `session/load`. `Ok(true)` when it started now.
    pub(super) fn start_session(
        &self,
        s: &mut Session,
        ctx: &egui::Context,
    ) -> Result<bool, NotReady> {
        if s.is_live() {
            return Ok(false);
        }
        let meta = s.thread.meta.clone();
        let Some(spec) = self.spec(&meta.agent).cloned() else {
            return Err(NotReady::Other(format!(
                "{} is no longer in the [agents] settings",
                meta.agent
            )));
        };
        let cmd = agent::command(&spec)?;
        let load = meta.session_id.clone();
        // A new thread starts in the ask mode on Windows only (ADR 0011 decision 7); a
        // reloaded one gets its own last mode back.
        let mode = if load.is_some() {
            meta.mode.clone()
        } else if cfg!(windows) {
            spec.ask_mode.clone()
        } else {
            None
        };
        let mcp = self.mcp.as_ref().and_then(crate::mcp::Handle::link);
        // The token tells the agent tools which thread asks (ADR 0026).
        if let (Some(l), Ok(mut callers)) = (&mcp, self.callers.lock()) {
            callers.insert(l.token.clone(), meta.id.clone());
        }
        let start = Start {
            folder: meta.work_folder().to_path_buf(),
            load: load.clone(),
            mode,
            checkpoint: self.trusted.then(|| meta.id.clone()),
            mcp,
        };
        let wire = self
            .agents
            .wire_log
            .then_some(self.state.as_ref())
            .flatten()
            .map(|d| d.join("logs").join(format!("acp-{}.jsonl", meta.id)));
        let conn = Connection::spawn(cmd, start, wire.as_deref(), Some(ctx.clone()))
            .map_err(|e| NotReady::Other(e.to_string()))?;
        s.attach(conn, load.is_some());
        Ok(true)
    }

    /// Once a frame from the app: runs the automations that are due, about every
    /// [`TICK`].
    pub fn tick(&mut self, ctx: &egui::Context) -> Vec<PanelEvent> {
        let mut out = Vec::new();
        self.gh_poll(ctx, &mut out);
        self.remote_poll(ctx);
        if self.last_tick.is_some_and(|t| t.elapsed() < TICK) || self.folder.is_none() {
            self.note(&out);
            return out;
        }
        self.last_tick = Some(Instant::now());
        ctx.request_repaint_after(TICK);
        let Some(dir) = self.threads_dir() else {
            return out;
        };
        if self.resumable.is_none() {
            self.refresh_threads();
        }
        self.tick_more(&mut out);
        if self.page == Page::Chat {
            self.board = crate::board::Board::load(&dir);
        }
        let (now, tod) = (now_secs(), crate::board::local_tod().unwrap_or(0));
        let due: Vec<u64> = self
            .board
            .automations
            .iter()
            .filter(|a| a.due(now, tod))
            .map(|a| a.id)
            .collect();
        for id in due {
            self.run_automation(id, ctx, &mut out);
        }
        self.note(&out);
        out
    }

    /// Runs automation `id` now: its prompt goes to its thread (the last run's, for
    /// `same_thread`) or a new one, in the background.
    pub(super) fn run_automation(
        &mut self,
        id: u64,
        ctx: &egui::Context,
        out: &mut Vec<PanelEvent>,
    ) {
        let (Some(folder), Some(dir)) = (self.folder.clone(), self.threads_dir()) else {
            return;
        };
        let Some(a) = self.board.automations.iter().find(|a| a.id == id).cloned() else {
            return;
        };
        let last = a.thread.clone().filter(|_| a.same_thread);
        let is = |s: &Session| Some(&s.thread.meta.id) == last.as_ref();
        // The same thread, shown, in the background or kept; else a new one.
        let shown = self.session.as_ref().is_some_and(is);
        let mut s = if shown {
            self.session.take()
        } else if let Some(i) = self.parked.iter().position(|p| is(&p.session)) {
            Some(self.parked.remove(i).session)
        } else {
            None
        }
        .unwrap_or_else(|| {
            let old = last
                .as_ref()
                .map(|id| dir.join(format!("{id}.jsonl")))
                .filter(|p| p.is_file())
                .and_then(|p| Thread::load(&p).ok().map(|(t, _)| t));
            Session::new(old.unwrap_or_else(|| Thread::new(&a.agent, &folder, Some(&dir))))
        });
        s.thread.edit_meta(|m| {
            m.automation = Some(a.name.clone());
            if m.title.is_empty() {
                m.title = a.name.chars().take(60).collect();
            }
        });
        let started = self.start_session(&mut s, ctx);
        // Queued behind a running turn, or until the agent is ready.
        let sent = started.is_ok() && s.prompt_with(&a.prompt, None, Vec::new());
        let thread = s.thread.meta.id.clone();
        if shown {
            self.session = Some(s);
        } else {
            let view = View {
                root: folder.clone(),
                ..View::default()
            };
            self.parked.push(Parked {
                session: s,
                view,
                attention: None,
            });
        }
        if let Err(e) = started {
            out.push(PanelEvent::Status(
                format!("Automation “{}” couldn't start: {}", a.name, why(&e)),
                true,
            ));
            return;
        }
        if let Some(b) = self.board.automations.iter_mut().find(|x| x.id == id) {
            b.last_run = Some(now_secs());
            b.thread = Some(thread);
        }
        if let Err(e) = self.board.save(&dir) {
            out.push(PanelEvent::Status(e, true));
        }
        if sent {
            out.push(PanelEvent::Status(
                format!("Automation “{}” ran", a.name),
                false,
            ));
        }
    }

    /// The board column of a to-do, from its thread's state.
    pub(super) fn column(&self, t: &Todo) -> Column {
        if t.done {
            return Column::Done;
        }
        let Some(id) = &t.thread else {
            return Column::ToDo;
        };
        let live = self
            .session
            .iter()
            .map(|s| (s, None))
            .chain(self.parked.iter().map(|p| (&p.session, p.attention)))
            .find(|(s, _)| &s.thread.meta.id == id);
        match live.map(|(s, a)| task_state(s, a).1) {
            Some("Working") => Column::Running,
            Some("Needs you" | "Stopped with an error") => Column::NeedsYou,
            _ => Column::Review,
        }
    }

    /// Shows the thread with id `id`, live or kept.
    pub(super) fn show_thread(&mut self, id: &str, out: &mut Vec<PanelEvent>) {
        self.page = Page::Chat;
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.thread.meta.id == id)
        {
            return;
        }
        if let Some(i) = self
            .parked
            .iter()
            .position(|p| p.session.thread.meta.id == id)
        {
            self.switch_to(i, out);
            return;
        }
        if let Some(path) = self.threads_dir().map(|d| d.join(format!("{id}.jsonl")))
            && path.is_file()
        {
            self.open_thread(&path, out);
        } else {
            out.push(PanelEvent::Status("That thread was deleted".into(), true));
        }
    }

    pub(super) fn board_click(
        &mut self,
        b: BoardClick,
        ctx: &egui::Context,
        editors: &Editors,
        out: &mut Vec<PanelEvent>,
    ) {
        let Some(dir) = self.threads_dir() else {
            return;
        };
        match b {
            BoardClick::AddTodo => {
                let text = self.todo_text.trim().to_owned();
                if text.is_empty() {
                    return;
                }
                let id = self.board.next_id();
                self.board.todos.push(Todo {
                    id,
                    text,
                    thread: None,
                    done: false,
                });
                self.todo_text.clear();
            }
            BoardClick::StartTodo(id, with) => {
                let Some(text) = self
                    .board
                    .todos
                    .iter()
                    .find(|t| t.id == id)
                    .map(|t| t.text.clone())
                else {
                    return;
                };
                let agent = with.unwrap_or_else(|| self.current.clone());
                self.new_thread(&agent, out);
                self.composer = text;
                self.send(ctx, editors, out);
                let thread = self
                    .session
                    .as_ref()
                    .filter(|s| s.thread.is_turn_running())
                    .map(|s| s.thread.meta.id.clone());
                if thread.is_none() {
                    // It couldn't start: the conversation says why.
                    self.page = Page::Chat;
                    return;
                }
                if let Some(t) = self.board.todos.iter_mut().find(|t| t.id == id) {
                    t.thread = thread;
                }
            }
            BoardClick::TodoDone(id) => {
                if let Some(t) = self.board.todos.iter_mut().find(|t| t.id == id) {
                    t.done = !t.done;
                }
            }
            BoardClick::DeleteTodo(id) => self.board.todos.retain(|t| t.id != id),
            BoardClick::OpenTodo(id) => {
                if let Some(t) = self
                    .board
                    .todos
                    .iter()
                    .find(|t| t.id == id)
                    .and_then(|t| t.thread.clone())
                {
                    self.show_thread(&t, out);
                }
                return;
            }
            BoardClick::AddAutomation => match self.parse_form() {
                Ok(a) => {
                    self.board.automations.push(a);
                    self.auto_form = AutoForm::default();
                }
                Err(e) => {
                    out.push(PanelEvent::Status(e, true));
                    return;
                }
            },
            BoardClick::RunNow(id) => {
                self.run_automation(id, ctx, out);
                return;
            }
            BoardClick::ToggleAutomation(id) => {
                if let Some(a) = self.board.automations.iter_mut().find(|a| a.id == id) {
                    a.enabled = !a.enabled;
                }
            }
            BoardClick::DeleteAutomation(id) => self.board.automations.retain(|a| a.id != id),
            BoardClick::OpenAutomation(id) => {
                if let Some(t) = self
                    .board
                    .automations
                    .iter()
                    .find(|a| a.id == id)
                    .and_then(|a| a.thread.clone())
                {
                    self.show_thread(&t, out);
                }
                return;
            }
        }
        if let Err(e) = self.board.save(&dir) {
            out.push(PanelEvent::Status(e, true));
        }
    }

    /// The Automations form as an automation, or what is wrong with it.
    fn parse_form(&mut self) -> Result<Automation, String> {
        let f = &self.auto_form;
        let (name, prompt) = (f.name.trim(), f.prompt.trim());
        if name.is_empty() || prompt.is_empty() {
            return Err("An automation needs a name and a prompt".into());
        }
        let when = match f.when.trim() {
            "" if f.daily => "09:00",
            "" => "60",
            w => w,
        };
        let schedule = parse_when(when, f.daily)?;
        let (name, prompt, same_thread) = (name.to_owned(), prompt.to_owned(), f.same_thread);
        let agent = if f.agent.is_empty() {
            self.current.clone()
        } else {
            f.agent.clone()
        };
        Ok(Automation {
            id: self.board.next_id(),
            name,
            prompt,
            agent,
            schedule,
            same_thread,
            thread: None,
            enabled: true,
            // The first run is at the first time due from now, not at once.
            last_run: Some(now_secs()),
        })
    }
}

/// `30` (minutes, at least 1) or, `daily`, `09:00`.
pub(super) fn parse_when(when: &str, daily: bool) -> Result<Schedule, String> {
    if daily {
        let (h, m) = when
            .split_once(':')
            .and_then(|(h, m)| Some((h.trim().parse::<u8>().ok()?, m.trim().parse::<u8>().ok()?)))
            .filter(|&(h, m)| h < 24 && m < 60)
            .ok_or("Write the time as HH:MM, such as 09:30")?;
        Ok(Schedule::Daily { hour: h, minute: m })
    } else {
        let minutes = when
            .parse::<u32>()
            .ok()
            .filter(|&m| m >= 1)
            .ok_or("Write how many minutes apart the runs are, such as 60")?;
        Ok(Schedule::Every { minutes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_schedule_is_read_from_the_form() {
        assert_eq!(parse_when("30", false), Ok(Schedule::Every { minutes: 30 }));
        assert!(parse_when("0", false).is_err());
        assert_eq!(
            parse_when("09:05", true),
            Ok(Schedule::Daily { hour: 9, minute: 5 })
        );
        assert!(parse_when("24:00", true).is_err());
        assert!(parse_when("nine", true).is_err());
    }
}
