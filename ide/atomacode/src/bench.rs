//! ADR 0006 benchmark gate: CPU time per frame of the code view, measured headless.
//!
//! One frame = `Context::run_ui` (input, edit, layout) + `Context::tessellate`. No window
//! and no GPU: rendering cost is not included. Sizes: generated Luau files of 1k, 20k and
//! 100k lines in a 1672x779 code view (the §2 1080p layout) at 1.0 pixels per point.
//!
//! The baseline is the `TextEdit` code view as design spec §4.12 planned it before ADR 0006.
//! It excludes the gutter and the bands (both are O(visible lines)).
//!
//! Run with:
//! `cargo test --release -p atomacode bench -- --ignored --nocapture --test-threads=1`

use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{
    Context, Event, Frame, Galley, Id, Margin, Pos2, RawInput, Rect, ScrollArea, TextBuffer,
    TextEdit, Ui, vec2,
};

use crate::buffer::{Document, Selection, Selections};
use crate::code_view::CodeView;
use crate::{luau, theme};

const SIZES: [usize; 3] = [1_000, 20_000, 100_000];
const KEYSTROKES: usize = 30;
const IDLE: usize = 10;
const SCROLLS: usize = 30;

/// A deterministic Luau file of exactly `lines` lines, built from one realistic block.
pub fn luau_file(lines: usize) -> String {
    let mut out = String::new();
    let mut n = 0;
    'outer: loop {
        let block = format!(
            "local Players = game:GetService(\"Players\")\n\
             -- Item {n}: keeps the score in sync\n\
             local function update{n}(player: Player, delta: number): number\n\
             \tlocal stats = player:FindFirstChild(\"leaderstats\")\n\
             \tif stats == nil then\n\
             \t\twarn(`no stats for {{player.Name}}`)\n\
             \t\treturn 0\n\
             \tend\n\
             \tlocal score = stats.Score.Value + delta * 1.5\n\
             \tstats.Score.Value = math.clamp(score, 0, 1e6)\n\
             \treturn score\n\
             end\n\
             \n"
        );
        for line in block.lines() {
            if n == lines {
                break 'outer;
            }
            out.push_str(line);
            out.push('\n');
            n += 1;
        }
    }
    out
}

/// Median, 95th percentile and maximum, in milliseconds.
pub struct Stats {
    pub median: f64,
    pub p95: f64,
    pub max: f64,
}

impl Stats {
    fn of(mut ms: Vec<f64>) -> Self {
        ms.sort_by(f64::total_cmp);
        let n = ms.len();
        Stats {
            median: ms[n / 2],
            p95: ms[(n * 95 / 100).min(n - 1)],
            max: ms[n - 1],
        }
    }
}

impl std::fmt::Display for Stats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:8.2} {:8.2} {:8.2}", self.median, self.p95, self.max)
    }
}

/// The `TextEdit` code view of the pre-ADR-0006 §4.12 plan.
struct TextEditView {
    text: String,
    /// Galley cache for the layouter: the last laid-out text and its galley. Comparing the
    /// text is O(N) memcmp; `TextEdit` gives the layouter no revision to key on.
    cache: Option<(String, Arc<Galley>)>,
    scroll: Option<f32>,
    /// Set the caret to this char index and focus the editor this frame.
    place_caret: Option<usize>,
}

impl TextEditView {
    fn ui(&mut self, ui: &mut Ui) {
        let id = Id::unique("code");
        let Self {
            text,
            cache,
            scroll,
            place_caret,
        } = self;
        if let Some(at) = place_caret.take() {
            let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
            state
                .cursor
                .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
            state.store(ui.ctx(), id);
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
        let font = theme::mono(theme::code_size());
        let digits = (text.lines().count().max(1).ilog10() + 1).max(3) as f32;
        let gutter_w = 4.0 + 8.0 + digits * 7.7 + 8.0;
        let mut layouter = |ui: &Ui, buf: &dyn TextBuffer, _wrap: f32| -> Arc<Galley> {
            if let Some((t, g)) = cache.as_ref()
                && t == buf.as_str()
            {
                return g.clone();
            }
            let g = ui.fonts_mut(|f| f.layout_job(luau::highlight(buf.as_str(), font.clone())));
            *cache = Some((buf.as_str().to_owned(), g.clone()));
            g
        };
        let mut area = ScrollArea::both().id_salt("code").auto_shrink([false; 2]);
        if let Some(y) = scroll.take() {
            area = area.vertical_scroll_offset(y);
        }
        area.show(ui, |ui| {
            TextEdit::multiline(text)
                .id(id)
                .code_editor()
                .font(font.clone())
                .desired_width(f32::INFINITY)
                .margin(Margin {
                    left: gutter_w as i8 + 8,
                    top: 8,
                    right: 8,
                    bottom: 8,
                })
                .layouter(&mut layouter)
                .frame(Frame::NONE)
                .show(ui);
        });
    }
}

/// Keystroke, idle and scroll statistics for one file size.
pub struct Report {
    pub lines: usize,
    pub bytes: usize,
    pub keystroke: Stats,
    pub idle: Stats,
    pub scroll: Stats,
}

fn frame(ctx: &Context, t: &mut f64, events: Vec<Event>, ui_fn: &mut dyn FnMut(&mut Ui)) -> f64 {
    *t += 1.0 / 60.0;
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1672.0, 779.0))),
        time: Some(*t),
        events,
        focused: true,
        ..Default::default()
    };
    let start = Instant::now();
    let mut out = ctx.run_ui(input, ui_fn);
    black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
    out.textures_delta.clear(); // no renderer here
    start.elapsed().as_secs_f64() * 1e3
}

fn textedit_report(lines: usize) -> Report {
    let ctx = Context::default();
    theme::choose(&ctx, false);
    let text = luau_file(lines);
    let bytes = text.len();
    let mid = text.chars().count() / 2;
    let mut view = TextEditView {
        text,
        cache: None,
        scroll: None,
        place_caret: Some(mid),
    };
    let mut t = 0.0;
    // Warm up: fonts, the first full layout, focus taking effect.
    for _ in 0..5 {
        frame(&ctx, &mut t, vec![], &mut |ui| view.ui(ui));
    }
    assert!(
        ctx.memory(|m| m.has_focus(Id::unique("code"))),
        "editor never got focus"
    );

    let keystroke = (0..KEYSTROKES)
        .map(|_| {
            frame(&ctx, &mut t, vec![Event::Text("x".into())], &mut |ui| {
                view.ui(ui)
            })
        })
        .collect();
    assert_eq!(
        view.text.len(),
        bytes + KEYSTROKES,
        "keystrokes were not applied"
    );
    let idle = (0..IDLE)
        .map(|_| frame(&ctx, &mut t, vec![], &mut |ui| view.ui(ui)))
        .collect();
    let scroll = (0..SCROLLS)
        .map(|k| {
            view.scroll = Some(k as f32 * 400.0);
            frame(&ctx, &mut t, vec![], &mut |ui| view.ui(ui))
        })
        .collect();
    Report {
        lines,
        bytes,
        keystroke: Stats::of(keystroke),
        idle: Stats::of(idle),
        scroll: Stats::of(scroll),
    }
}

/// The ADR 0006 code view, with the same sequence as the baseline. Unlike the baseline it
/// also paints the gutter and the bands.
fn code_view_report(lines: usize) -> Report {
    code_view_carets_report(lines, 1)
}

/// As [`code_view_report`], typing at `carets` carets spread evenly through the file
/// (roadmap M7: 100 carets).
fn code_view_carets_report(lines: usize, carets: usize) -> Report {
    code_view_full_report(lines, carets, false)
}

/// As [`code_view_report`], with every top-level indentation range folded (roadmap M7: many
/// folds). It prints how many lines that hides.
fn code_view_folded_report(lines: usize) -> Report {
    code_view_full_report(lines, 1, true)
}

fn code_view_full_report(lines: usize, carets: usize, folded: bool) -> Report {
    code_view_options_report(lines, carets, folded, Default::default())
}

/// [`code_view_full_report`] with the view's options (ADR 0023): wrap and the minimap.
fn code_view_options_report(
    lines: usize,
    carets: usize,
    folded: bool,
    options: crate::code_view::ViewOptions,
) -> Report {
    let ctx = Context::default();
    theme::choose(&ctx, false);
    let text = luau_file(lines);
    let bytes = text.len();
    let mut doc = Document::new(&text);
    let len = doc.rope().len_chars();
    // One caret: the middle. More: evenly spaced, the primary in the middle.
    let sels: Vec<Selection> = (0..carets)
        .map(|k| Selection::caret(len * (2 * k + 1) / (2 * carets)))
        .collect();
    doc.set_selections(Selections::new(sels, carets / 2));
    let mut view = CodeView::new(Id::unique("code"));
    view.options = options;
    if folded {
        view.fold_all(&mut doc);
        let shown = view.folds.rows(doc.rope().len_lines());
        println!(
            "  {lines} lines: {} folds, {shown} rows ({} lines hidden)",
            view.folds.count(),
            doc.rope().len_lines() - shown
        );
    }
    view.request_focus();
    let mut t = 0.0;
    for _ in 0..5 {
        frame(&ctx, &mut t, vec![], &mut |ui| {
            view.show(ui, &mut doc);
        });
    }
    assert!(
        ctx.memory(|m| m.has_focus(Id::unique("code"))),
        "code view never got focus"
    );

    let keystroke = (0..KEYSTROKES)
        .map(|_| {
            frame(&ctx, &mut t, vec![Event::Text("x".into())], &mut |ui| {
                view.show(ui, &mut doc);
            })
        })
        .collect();
    assert_eq!(
        doc.rope().len_bytes(),
        bytes + KEYSTROKES * carets,
        "keystrokes were not applied"
    );
    let idle = (0..IDLE)
        .map(|_| {
            frame(&ctx, &mut t, vec![], &mut |ui| {
                view.show(ui, &mut doc);
            })
        })
        .collect();
    let scroll = (0..SCROLLS)
        .map(|k| {
            view.scroll_to(k as f32 * 400.0);
            frame(&ctx, &mut t, vec![], &mut |ui| {
                view.show(ui, &mut doc);
            })
        })
        .collect();
    Report {
        lines,
        bytes,
        keystroke: Stats::of(keystroke),
        idle: Stats::of(idle),
        scroll: Stats::of(scroll),
    }
}

/// The code view with a language server attached (roadmap M6 gate): each frame also polls
/// and syncs the server and runs code intelligence, as the app does. The real luau-lsp when
/// `ATOMACODE_LUAU_LSP` is set, else the in-process fake server.
fn lsp_report(lines: usize) -> Report {
    use crate::intel::Intel;
    use crate::lsp::Lsp;
    let ctx = Context::default();
    theme::choose(&ctx, false);
    let root = crate::lsp::tests::temp_folder(&format!("bench-{lines}"));
    let text = luau_file(lines);
    let bytes = text.len();
    let (mut e, path) = crate::lsp::tests::open(&root, "Bench.luau", &text);
    let mut lsp = match std::env::var("ATOMACODE_LUAU_LSP") {
        Ok(exe) => {
            let mut lsp = Lsp::new(None);
            let (mut s, _) = crate::lsp::from_settings(None, None);
            s.servers[0].command = exe;
            lsp.set_settings(s);
            lsp.set_folder(Some(root.clone()));
            lsp
        }
        Err(_) => crate::lsp::tests::fake_lsp_unlimited(&root),
    };
    let mut intel = Intel::default();
    let mid = e.bufs[0].text.rope().len_chars() / 2;
    e.bufs[0]
        .text
        .set_selections(Selections::single(Selection::caret(mid)));
    e.bufs[0].view.request_focus();
    let mut t = 0.0;
    let mut step = |t: &mut f64, events, e: &mut crate::editor::Editors, lsp: &mut Lsp| {
        frame(&ctx, t, events, &mut |ui| {
            let b = &mut e.bufs[0];
            b.view.show(ui, &mut b.text);
            let mut out = Vec::new();
            lsp.poll(&mut out);
            lsp.sync(e, &mut out);
            black_box(intel.frame(ui.ctx(), lsp, e));
        })
    };
    // Until the server has the file open, then the warm-up frames.
    let until = Instant::now() + std::time::Duration::from_secs(60);
    while lsp.capabilities(&path).is_none() {
        assert!(Instant::now() < until, "the server never started");
        step(&mut t, vec![], &mut e, &mut lsp);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    for _ in 0..5 {
        step(&mut t, vec![], &mut e, &mut lsp);
    }
    let keystroke = (0..KEYSTROKES)
        .map(|_| step(&mut t, vec![Event::Text("x".into())], &mut e, &mut lsp))
        .collect();
    let idle = (0..IDLE)
        .map(|_| step(&mut t, vec![], &mut e, &mut lsp))
        .collect();
    let scroll = (0..SCROLLS)
        .map(|k| {
            e.bufs[0].view.scroll_to(k as f32 * 400.0);
            step(&mut t, vec![], &mut e, &mut lsp)
        })
        .collect();
    assert_eq!(
        e.bufs[0].text.rope().len_bytes(),
        bytes + KEYSTROKES,
        "keystrokes were not applied"
    );
    lsp.shutdown();
    Report {
        lines,
        bytes,
        keystroke: Stats::of(keystroke),
        idle: Stats::of(idle),
        scroll: Stats::of(scroll),
    }
}

/// The code view with code intelligence and no language server (§4.28 word completion):
/// typing `scor ` over and over at the start of the middle line, so every fifth keystroke
/// opens the word list (its third letter) and the space closes it; with `words` false, the
/// same typing with word completion off (as before it). Returns the report and the times of
/// the keystrokes that open the list.
///
/// It warms up 30 frames, not 5: the code view's own work on a 100k-line file takes the
/// first dozen frames after opening at about 4.5 ms each [measured, 2026-11-19, word
/// completion off], which is not what this measures.
fn no_server_report(lines: usize, words: bool) -> (Report, Stats) {
    no_server_file_report("Bench.luau", &luau_file(lines), words)
}

/// As [`no_server_report`], for the file `name` holding `text`.
fn no_server_file_report(name: &str, text: &str, words: bool) -> (Report, Stats) {
    use crate::intel::Intel;
    use crate::lsp::Lsp;
    let ctx = Context::default();
    theme::choose(&ctx, false);
    let lines = text.lines().count();
    let root = crate::lsp::tests::temp_folder(&format!("bench-words-{name}-{lines}-{words}"));
    let bytes = text.len();
    let (mut e, _) = crate::lsp::tests::open(&root, name, text);
    // No folder: no server starts.
    let mut lsp = Lsp::new(None);
    let mut intel = Intel::default();
    intel.set_word_completion(words);
    let mid = e.bufs[0].text.rope().line_to_char(lines / 2);
    e.bufs[0]
        .text
        .set_selections(Selections::single(Selection::caret(mid)));
    e.bufs[0].view.request_focus();
    let mut t = 0.0;
    let mut step = |t: &mut f64, events, e: &mut crate::editor::Editors, lsp: &mut Lsp| {
        frame(&ctx, t, events, &mut |ui| {
            let b = &mut e.bufs[0];
            b.view.show(ui, &mut b.text);
            black_box(intel.frame(ui.ctx(), lsp, e));
        })
    };
    for _ in 0..30 {
        step(&mut t, vec![], &mut e, &mut lsp);
    }
    let keys = ["s", "c", "o", "r", " "];
    let keystroke: Vec<f64> = (0..KEYSTROKES)
        .map(|k| {
            step(
                &mut t,
                vec![Event::Text(keys[k % 5].into())],
                &mut e,
                &mut lsp,
            )
        })
        .collect();
    let opens: Vec<f64> = keystroke.iter().skip(2).step_by(5).copied().collect();
    let idle = (0..IDLE)
        .map(|_| step(&mut t, vec![], &mut e, &mut lsp))
        .collect();
    let scroll = (0..SCROLLS)
        .map(|k| {
            e.bufs[0].view.scroll_to(k as f32 * 400.0);
            step(&mut t, vec![], &mut e, &mut lsp)
        })
        .collect();
    assert_eq!(
        e.bufs[0].text.rope().len_bytes(),
        bytes + KEYSTROKES,
        "keystrokes were not applied"
    );
    let report = Report {
        lines,
        bytes,
        keystroke: Stats::of(keystroke),
        idle: Stats::of(idle),
        scroll: Stats::of(scroll),
    };
    (report, Stats::of(opens))
}

/// One line of `bytes` of `unit` repeated, no line break (B3: a one-line hex dump, minified
/// JSON): the first frame with the caret in the middle, typing there, idle frames, then the
/// caret sent to 30 places along the line, each a sideways (or, wrapped, a vertical) scroll;
/// the frame that asks for the scroll and the one that shows it are both counted.
fn long_line_report(bytes: usize, wrap: bool, (name, unit): (&str, &str)) {
    let ctx = Context::default();
    theme::choose(&ctx, false);
    let mut doc = Document::new(&unit.repeat(bytes / unit.len()));
    let len = doc.rope().len_chars();
    doc.set_selections(Selections::single(Selection::caret(len / 2)));
    let mut view = CodeView::new(Id::unique("code"));
    view.options.wrap = wrap;
    view.request_focus();
    view.reveal_caret();
    let mut t = 0.0;
    let show = |t: &mut f64, events, view: &mut CodeView, doc: &mut Document| {
        frame(&ctx, t, events, &mut |ui| {
            view.show(ui, doc);
        })
    };
    let first = show(&mut t, vec![], &mut view, &mut doc);
    for _ in 0..4 {
        show(&mut t, vec![], &mut view, &mut doc);
    }
    let keystroke: Vec<f64> = (0..KEYSTROKES)
        .map(|_| show(&mut t, vec![Event::Text("x".into())], &mut view, &mut doc))
        .collect();
    assert_eq!(
        doc.rope().len_chars(),
        len + KEYSTROKES,
        "keystrokes applied"
    );
    let idle: Vec<f64> = (0..IDLE)
        .map(|_| show(&mut t, vec![], &mut view, &mut doc))
        .collect();
    let mut along = Vec::new();
    for k in 0..SCROLLS {
        let at = doc.rope().len_chars() * k / SCROLLS;
        doc.set_selections(Selections::single(Selection::caret(at)));
        view.reveal_caret();
        along.push(show(&mut t, vec![], &mut view, &mut doc));
        along.push(show(&mut t, vec![], &mut view, &mut doc));
    }
    println!(
        "{:>3} MB {name:>5} {:>9} | first {first:8.2} | {} | {} | {}",
        bytes >> 20,
        if wrap { "wrapped" } else { "unwrapped" },
        Stats::of(keystroke),
        Stats::of(idle),
        Stats::of(along)
    );
}

pub fn print(name: &str, reports: &[Report]) {
    println!("\n{name}: CPU ms per frame (median p95 max)");
    println!(
        "{:>7} {:>9} | {:^26} | {:^26} | {:^26}",
        "lines", "bytes", "keystroke", "idle (focused)", "scroll"
    );
    for r in reports {
        println!(
            "{:>7} {:>9} | {} | {} | {}",
            r.lines, r.bytes, r.keystroke, r.idle, r.scroll
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_file_has_exact_line_count() {
        for n in [0, 1, 13, 14, 1_000] {
            assert_eq!(luau_file(n).lines().count(), n);
        }
    }

    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_tokenize() {
        println!("\nluau::tokenize over the whole text, ms (median of 9)");
        for n in SIZES {
            let text = luau_file(n);
            let mut ms: Vec<f64> = (0..9)
                .map(|_| {
                    let t = Instant::now();
                    black_box(luau::tokenize(black_box(&text)));
                    t.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            ms.sort_by(f64::total_cmp);
            println!("{n:>7} lines: {:8.2}", ms[4]);
        }
    }

    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_code_view() {
        let reports: Vec<Report> = SIZES.iter().map(|&n| code_view_report(n)).collect();
        print("Code view (ADR 0006)", &reports);
    }

    /// ADR 0006, amended 2026-11-15: soft wrap and the minimap on. The file's lines are
    /// short, so this measures keeping each line's rows and drawing the minimap, not wrapping
    /// itself (whose layout egui caches as it does an unwrapped line's).
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_code_view_wrap_and_minimap() {
        let on = |wrap, minimap| crate::code_view::ViewOptions {
            wrap,
            minimap,
            ..Default::default()
        };
        for (name, options) in [
            ("wrap", on(true, false)),
            ("minimap", on(false, true)),
            ("wrap and minimap", on(true, true)),
        ] {
            let reports: Vec<Report> = SIZES
                .iter()
                .map(|&n| code_view_options_report(n, 1, false, options))
                .collect();
            print(&format!("Code view, {name}"), &reports);
        }
    }

    /// B3, ADR 0006 amended 2026-11-16: a single line of 1 MB and of 10 MB, unwrapped and
    /// wrapped. Memory is not counted here; read the process's peak working set from outside.
    /// "hex" is hex digits only; "mixed" (added 2026-11-16) has a tab, CJK, an accent and an
    /// emoji in every 32 chars, each put in a cell of its own.
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_code_view_long_line() {
        println!("\nCode view, one long line: CPU ms per frame (median p95 max)");
        println!(
            "{:>22} | {:>14} | {:^26} | {:^26} | {:^26}",
            "", "", "keystroke", "idle (focused)", "caret along the line"
        );
        let hex = ("hex", "0123456789abcdef");
        let mixed = (
            "mixed",
            "key\t\u{4e2d}\u{6587}\u{5b57} = \"caf\u{e9}\" \u{1f600} 0123456789ab;",
        );
        for unit in [hex, mixed] {
            for bytes in [1 << 20, 10 << 20] {
                for wrap in [false, true] {
                    long_line_report(bytes, wrap, unit);
                }
            }
        }
    }

    /// ADR 0020 decision 11: what the built-in grammars cost at start, when the registry is
    /// built, and when a language's first file opens. The baseline is the four built-in
    /// extensions of 2026-11-14 (JSON, Markdown, TOML, YAML).
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_built_in_grammars() {
        use crate::grammar::Grammars;
        let ms = |s: Instant| s.elapsed().as_secs_f64() * 1000.0;
        let four = ["json", "markdown", "toml", "yaml", "language-servers"];
        println!();
        for (name, only_four) in [("the four of 2026-11-14", true), ("all built in", false)] {
            let (mut load, mut build) = (Vec::new(), Vec::new());
            let mut count = 0;
            for _ in 0..15 {
                let s = Instant::now();
                let mut list = crate::ext::builtin();
                load.push(ms(s));
                if only_four {
                    list.retain(|e| four.iter().any(|f| e.id == format!("atomacode.{f}")));
                }
                count = list.iter().map(|e| e.grammars.len()).sum::<usize>();
                let s = Instant::now();
                let (g, problems) = Grammars::new(&list, None);
                build.push(ms(s));
                assert!(problems.is_empty(), "{problems:?}");
                drop(g);
            }
            let (l, b) = (Stats::of(load), Stats::of(build));
            println!(
                "Built-in grammars, {name}: {count} grammars; reading the manifests ms median {:.2} max {:.2}; building the registry ms median {:.2} max {:.2}",
                l.median, l.max, b.median, b.max
            );
        }
        // The first file of a language: its tokenizer is made, then its first line is read.
        let list = crate::ext::builtin();
        for (file, line) in [
            ("a.json", "{ \"k\": [1, true] }"),
            ("a.py", "def f(n): return \"x\"  # c"),
            ("a.rs", "fn main() { let s = \"x\"; } // c"),
            ("a.ts", "const s: string = \"x\"; // c"),
            ("a.cpp", "int main() { auto s = \"x\"; } // c"),
            ("a.html", "<p class=\"x\">t</p> <!-- c -->"),
        ] {
            let (g, _) = Grammars::new(&list, None);
            let language = g.language(std::path::Path::new(file)).unwrap();
            let s = Instant::now();
            let mut lexer = g.lexer(language).unwrap();
            let made = ms(s);
            let s = Instant::now();
            let state = lexer.initial();
            let mut out = Vec::new();
            lexer.line(line, &state, true, &mut out);
            let first = ms(s);
            let s = Instant::now();
            let mut again = Vec::new();
            lexer.line(line, &state, true, &mut again);
            println!(
                "First {file}: tokenizer ms {made:.2}; first line ms {first:.2}; the same line again ms {:.3}",
                ms(s)
            );
        }
    }

    /// ADR 0021 decision 4: what one reading of a running task's problems costs on a full
    /// scrollback: a build's usual mix (one line in 100 is a problem), and the worst case
    /// (every line is one). It runs at most once a second per task whose output changed.
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_task_problems() {
        use crate::terminal::{Terminal, default_shell};
        let dir = std::env::temp_dir().join(format!("atomacode-taskbench-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let shell = default_shell().unwrap();
        println!();
        for (name, every) in [("one line in 100", 100), ("every line", 1)] {
            let lines: String = (0..12_000)
                .map(|i| match i % every {
                    0 => format!(
                        "src/main.rs:{}:5: warning: unused variable: `x{i}`\n",
                        i + 1
                    ),
                    _ => format!("   Compiling crate-number-{i} v0.1.0 (C:/work/crates/c{i})\n"),
                })
                .collect();
            std::fs::write(dir.join("build.txt"), lines + "the end 11999\n").unwrap();
            let id = Id::unique(("tasks", every));
            let mut t = Terminal::start(&shell, Some(&dir), Some(ctx.clone()), id).unwrap();
            let mut time = 0.0;
            let draw = |t: &mut Terminal, time: &mut f64| {
                frame(&ctx, time, vec![], &mut |ui| {
                    t.poll();
                    let r = ui.max_rect();
                    t.ui(ui, r);
                })
            };
            for _ in 0..100 {
                draw(&mut t, &mut time);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let cmd = if cfg!(windows) {
                "cmd /c type build.txt\r"
            } else {
                "cat build.txt\r"
            };
            t.write(cmd.as_bytes().to_vec());
            let start = Instant::now();
            while !t.screen_text().contains("the end 11999") {
                assert!(start.elapsed().as_secs() < 60, "the output didn't finish");
                draw(&mut t, &mut time);
            }
            let matcher = crate::tasks::Matcher::Builtin("rustc".into());
            let (mut read, mut matched, mut live) = (Vec::new(), Vec::new(), Vec::new());
            let (mut kept, mut found) = (0, 0);
            for _ in 0..20 {
                let s = Instant::now();
                let text = t.all_text();
                read.push(s.elapsed().as_secs_f64() * 1000.0);
                let s = Instant::now();
                let p = crate::tasks::problems(&matcher, &text, &dir, "bench");
                matched.push(s.elapsed().as_secs_f64() * 1000.0);
                kept = text.lines().count();
                found = p.values().map(Vec::len).sum();
                // As read while the task runs: the first `LIVE_MAX` problems.
                let s = Instant::now();
                let max = crate::tasks::LIVE_MAX;
                crate::tasks::problems_up_to(&matcher, &text, &dir, "bench", max);
                live.push(s.elapsed().as_secs_f64() * 1000.0);
            }
            let (r, m, l) = (Stats::of(read), Stats::of(matched), Stats::of(live));
            println!(
                "Task problems, {name}: {kept} lines kept, {found} problems: read ms median {:.2} max {:.2}; match ms median {:.2} max {:.2}; match while running ms median {:.2} max {:.2}",
                r.median, r.max, m.median, m.max, l.median, l.max
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// Roadmap M8 gates: a 200,000-line burst through the default shell with no frame over
    /// 33 ms, then no repaint requested while idle.
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_terminal_burst() {
        use crate::terminal::{Terminal, default_shell};
        let dir = std::env::temp_dir().join(format!("atomacode-burst-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("burst.txt");
        let lines: String = (0..200_000).map(|i| format!("burst line {i}\n")).collect();
        std::fs::write(&file, lines).unwrap();
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let shell = default_shell().unwrap();
        let mut t =
            Terminal::start(&shell, Some(&dir), Some(ctx.clone()), Id::unique("burst")).unwrap();
        let mut time = 0.0;
        let draw = |t: &mut Terminal, time: &mut f64| {
            frame(&ctx, time, vec![], &mut |ui| {
                t.poll();
                let r = ui.max_rect();
                t.ui(ui, r);
            })
        };
        // Wait for the prompt, then dump the file.
        for _ in 0..100 {
            draw(&mut t, &mut time);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let cmd = if cfg!(windows) {
            "cmd /c type burst.txt\r"
        } else {
            "cat burst.txt\r"
        };
        t.write(cmd.as_bytes().to_vec());
        let start = Instant::now();
        let mut ms = Vec::new();
        while start.elapsed() < std::time::Duration::from_secs(60) {
            ms.push(draw(&mut t, &mut time));
            if t.screen_text().contains("burst line 199999") {
                break;
            }
        }
        let took = start.elapsed();
        assert!(
            t.screen_text().contains("burst line 199999"),
            "the burst didn't finish"
        );
        let s = Stats::of(ms.clone());
        println!(
            "\nTerminal burst, 200,000 lines: {:.1} s, {} frames, CPU ms median {:.2} p95 {:.2} max {:.2}",
            took.as_secs_f64(),
            ms.len(),
            s.median,
            s.p95,
            s.max
        );
        // Idle: once the output has settled, nothing asks for another frame.
        std::thread::sleep(std::time::Duration::from_millis(500));
        draw(&mut t, &mut time);
        draw(&mut t, &mut time);
        let idle = !ctx.has_requested_repaint();
        println!("Idle after the burst: repaint requested = {}", !idle);
        drop(t);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(s.max < 33.0, "{s}");
        assert!(idle, "an idle terminal asked for a repaint");
    }

    /// Roadmap M9 gate: status on 50,000 files never blocks the UI. A real repository with
    /// 50,000 untracked files; every frame while git's status arrives on its thread and the
    /// Source control view shows it and scrolls through it. Max under 16 ms.
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_git_status_50k() {
        use crate::git::Git;
        use crate::scm::ScmView;
        use egui::{Modifiers, MouseWheelSource, MouseWheelUnit, TouchPhase, pos2};
        let dir = std::env::temp_dir().join(format!("atomacode-git50k-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let git_ok = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&dir)
            .status()
            .is_ok_and(|s| s.success());
        assert!(git_ok, "this benchmark needs git on PATH");
        for d in 0..500 {
            let sub = dir.join(format!("d{d:03}"));
            std::fs::create_dir_all(&sub).unwrap();
            for f in 0..100 {
                std::fs::write(sub.join(format!("f{f:03}.luau")), "return 1\n").unwrap();
            }
        }
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let mut git = Git::open(&dir, Some(ctx.clone()), true);
        let mut view = ScmView::default();
        let mut time = 0.0;
        let mut ms = Vec::new();
        let start = Instant::now();
        let wheel = || {
            vec![
                Event::PointerMoved(pos2(300.0, 400.0)),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0.0, -900.0),
                    phase: TouchPhase::Move,
                    source: MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        let mut shown = 0;
        while start.elapsed() < std::time::Duration::from_secs(120) {
            let events = if git.status.changes.len() == 50_000 {
                wheel()
            } else {
                vec![]
            };
            ms.push(frame(&ctx, &mut time, events, &mut |ui| {
                git.poll();
                let _ = view.ui(ui, &git, &dir);
            }));
            if git.status.changes.len() == 50_000 {
                shown += 1;
                if shown == 120 {
                    break;
                }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(git.status.changes.len(), 50_000, "the status didn't arrive");
        let s = Stats::of(ms.clone());
        println!(
            "\nGit status, 50,000 untracked files: arrived after {:.1} s; {} frames, CPU ms median {:.2} p95 {:.2} max {:.2}",
            start.elapsed().as_secs_f64(),
            ms.len(),
            s.median,
            s.p95,
            s.max
        );
        assert!(s.max < 16.0, "{s}");
    }

    /// Roadmap M7 gate: the first jump deep into a fresh 100k-line file, every frame until
    /// the viewport is lexed, max under 16 ms.
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_first_deep_jump() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let mut doc = Document::new(&luau_file(100_000));
        let mut view = CodeView::new(Id::unique("code"));
        view.request_focus();
        let mut t = 0.0;
        for _ in 0..3 {
            frame(&ctx, &mut t, vec![], &mut |ui| {
                view.show(ui, &mut doc);
            });
        }
        view.jump(&mut doc, 60_000, 1);
        let mut ms = Vec::new();
        // Until the highlighting has caught up, then two more.
        let mut settled = 0;
        while settled < 2 && ms.len() < 500 {
            let f = frame(&ctx, &mut t, vec![], &mut |ui| {
                view.show(ui, &mut doc);
            });
            ms.push(f);
            if !ctx.has_requested_repaint() {
                settled += 1;
            }
        }
        let s = Stats::of(ms.clone());
        println!(
            "\nFirst jump to line 60,000 of 100k: {} frames, CPU ms median {:.2} max {:.2}",
            ms.len(),
            s.median,
            s.max
        );
        assert!(s.max < 16.0, "{s}");
    }

    /// M16a: bracket matching asks the lexed tokens whether a bracket is code or text. Its
    /// worst case is a bracket with no partner at the end of a file whose lines are all
    /// lexed: each frame walks back the whole reach. Frames with the caret after such a
    /// bracket, against the caret one char on, where nothing is searched.
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_bracket_match() {
        let ctx = Context::default();
        theme::choose(&ctx, false);
        let mut doc = Document::new(&(luau_file(100_000) + ")x"));
        let len = doc.rope().len_chars();
        let mut view = CodeView::new(Id::unique("code"));
        let mut t = 0.0;
        let last = doc.rope().len_lines();
        view.jump(&mut doc, last, 1);
        // Until the highlighting has reached the last line.
        for _ in 0..2_000 {
            frame(&ctx, &mut t, vec![], &mut |ui| {
                view.show(ui, &mut doc);
            });
            if !ctx.has_requested_repaint() {
                break;
            }
        }
        let mut frames = |at: usize| {
            doc.set_selections(Selections::single(Selection::caret(at)));
            let ms = (0..KEYSTROKES).map(|_| {
                frame(&ctx, &mut t, vec![], &mut |ui| {
                    view.show(ui, &mut doc);
                })
            });
            Stats::of(ms.collect())
        };
        let (with, without) = (frames(len - 1), frames(len));
        println!("\nBracket with no partner, 100k lines: CPU ms per frame (median p95 max)");
        println!("  searching {with}\n  not       {without}");
        assert!(with.median < 8.0, "{with}");
    }

    /// ADR 0020: a file coloured by an extension's grammar. The first jump to the middle,
    /// every frame until the viewport is coloured (max under 16 ms), then typing there
    /// (median under 8 ms).
    ///
    /// It needs real inputs, which are not in the repository:
    /// - `ATOMACODE_BENCH_EXTENSIONS`: a folder of unpacked extensions, as `extensions/` in
    ///   the state folder;
    /// - `ATOMACODE_BENCH_FILE`: a source file of one of their languages.
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_code_view_grammar() {
        use std::path::PathBuf;
        let env = |name| std::env::var_os(name).map(PathBuf::from);
        let (Some(exts), Some(file)) = (
            env("ATOMACODE_BENCH_EXTENSIONS"),
            env("ATOMACODE_BENCH_FILE"),
        ) else {
            println!("\nskipped: set ATOMACODE_BENCH_EXTENSIONS and ATOMACODE_BENCH_FILE");
            return;
        };
        let (found, problems) = crate::ext::scan(&exts);
        let (grammars, more) = crate::grammar::Grammars::new(&found, None);
        for p in problems.iter().chain(&more) {
            println!("  {p}");
        }
        let language = grammars
            .language(&file)
            .expect("no extension claims this file");
        let lexer = grammars.lexer(language).expect("its grammar loads");
        let text = std::fs::read_to_string(&file).unwrap();

        let ctx = Context::default();
        theme::choose(&ctx, false);
        let mut doc = Document::new(&text);
        let lines = doc.rope().len_lines();
        let mut view = CodeView::new(Id::unique("code"));
        view.set_lexer(crate::code_view::Lexer::Grammar(Box::new(lexer)));
        view.request_focus();
        let mut t = 0.0;
        let mut top = Vec::new();
        for _ in 0..3 {
            top.push(frame(&ctx, &mut t, vec![], &mut |ui| {
                view.show(ui, &mut doc);
            }));
        }
        view.jump(&mut doc, lines / 2, 1);
        let mut pass = Vec::new();
        let mut settled = 0;
        while settled < 2 && pass.len() < 5_000 {
            let f = frame(&ctx, &mut t, vec![], &mut |ui| {
                view.show(ui, &mut doc);
            });
            pass.push(f);
            if !ctx.has_requested_repaint() {
                settled += 1;
            }
        }
        let keystroke: Vec<f64> = (0..KEYSTROKES)
            .map(|_| {
                frame(&ctx, &mut t, vec![Event::Text("x".into())], &mut |ui| {
                    view.show(ui, &mut doc);
                })
            })
            .collect();
        let (pass_ms, frames) = (pass.iter().sum::<f64>(), pass.len());
        let (pass, keystroke) = (Stats::of(pass), Stats::of(keystroke));
        println!(
            "\nGrammar `{}`, {lines} lines, CPU ms\n  first frame {:.2}\n  jump to the middle: {frames} frames, {pass_ms:.0} ms in all, per frame (median p95 max) {pass}\n  keystroke there (median p95 max) {keystroke}",
            language.id, top[0]
        );
        assert!(pass.max < 16.0, "{pass}");
        assert!(keystroke.median < 8.0, "{keystroke}");
    }

    /// Roadmap M7: typing with the whole file folded.
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_code_view_folded() {
        let reports: Vec<Report> = SIZES.iter().map(|&n| code_view_folded_report(n)).collect();
        print("Code view, all folded", &reports);
        let big = reports.last().unwrap();
        assert!(big.keystroke.median < 8.0, "{}", big.keystroke);
    }

    /// Roadmap M7: 100 carets typing at once.
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_code_view_100_carets() {
        let reports: Vec<Report> = SIZES
            .iter()
            .map(|&n| code_view_carets_report(n, 100))
            .collect();
        print("Code view, 100 carets", &reports);
        let big = reports.last().unwrap();
        assert!(big.keystroke.median < 8.0, "{}", big.keystroke);
    }

    /// Roadmap M6 gate: 100k lines with a server attached, median under 8 ms per keystroke.
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_code_view_with_lsp() {
        let reports: Vec<Report> = SIZES.iter().map(|&n| lsp_report(n)).collect();
        let server = match std::env::var("ATOMACODE_LUAU_LSP") {
            Ok(_) => "luau-lsp",
            Err(_) => "fake server",
        };
        print(&format!("Code view with LSP ({server})"), &reports);
        let big = reports.last().unwrap();
        assert!(big.keystroke.median < 8.0, "{}", big.keystroke);
    }

    /// §4.28 word completion gate: 100k lines with no server, median under 8 ms and p95 under
    /// 16 ms per keystroke, the keystrokes that open the word list included.
    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_code_view_no_server() {
        let mut last = None;
        for words in [false, true] {
            let (reports, opens): (Vec<Report>, Vec<Stats>) =
                SIZES.iter().map(|&n| no_server_report(n, words)).unzip();
            let on = if words { "on" } else { "off" };
            print(
                &format!("Code view, no server, word completion {on}"),
                &reports,
            );
            for (r, o) in reports.iter().zip(&opens) {
                println!(
                    "{:>7} lines: the keystrokes that open the list {o}",
                    r.lines
                );
            }
            last = reports.into_iter().zip(opens).next_back();
        }
        let (big, opens) = last.as_ref().unwrap();
        assert!(big.keystroke.median < 8.0, "{}", big.keystroke);
        assert!(big.keystroke.p95 < 16.0, "{}", big.keystroke);
        assert!(opens.max < 16.0, "{opens}");
        // Few words on long lines: 20,000 lines of 996 chars of numbers (20 MB), which the
        // word cap doesn't stop; only the byte budget does.
        let numbers = "12345,".repeat(166)
            + "
";
        let csv = numbers.repeat(20_000);
        let (r, opens) = no_server_file_report("Data.csv", &csv, true);
        print(
            "Code view, no server, word completion on, numeric CSV",
            &[r],
        );
        println!(
            "{:>7} lines: the keystrokes that open the list {opens}",
            20_000
        );
        assert!(opens.max < 16.0, "{opens}");
    }

    #[test]
    #[ignore = "benchmark: run in --release with --ignored --nocapture"]
    fn bench_textedit_baseline() {
        let reports: Vec<Report> = SIZES.iter().map(|&n| textedit_report(n)).collect();
        print("TextEdit baseline (pre-ADR-0006 §4.12)", &reports);
    }
}
