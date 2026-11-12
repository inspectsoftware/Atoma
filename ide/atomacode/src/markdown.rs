//! Markdown views (ADR 0009 decision 7) for agent transcripts (M5) and hovers (M6).
//!
//! The text is parsed by `pulldown-cmark` into blocks (paragraphs, headings, code, list items,
//! table rows, rules). Each block is laid out once per width, and only blocks inside the clip
//! rect are laid out or drawn; the rest count with an estimated height. Appending text (an
//! agent streaming) re-parses only the last two top-level blocks.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the agent transcript (roadmap M5) and LSP hovers (M6)"
    )
)]

use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Color32, Galley, Rect, Sense, Stroke, Ui, pos2, vec2};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::theme;

/// Space between blocks, and the indent per list or quote level.
const GAP: f32 = 8.0;
const INDENT: f32 = 18.0;
const CODE_PAD: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text,
    Code,
    Rule,
}

/// One laid-out unit of the document.
#[derive(Clone)]
struct Block {
    kind: Kind,
    /// List and quote nesting.
    indent: u8,
    /// Inside a quote: a bar runs down the left.
    quote: bool,
    /// `•` or `3.`, drawn in the indent before the first line.
    marker: Option<String>,
    job: LayoutJob,
    /// A code block's text, collected until the block ends (its last line break dropped).
    code: String,
}

impl Block {
    fn new(kind: Kind, indent: u8, quote: bool, marker: Option<String>) -> Self {
        Block {
            kind,
            indent,
            quote,
            marker,
            job: LayoutJob::default(),
            code: String::new(),
        }
    }
}

/// The inline styles in effect.
#[derive(Clone, Copy, Default)]
struct Style {
    strong: bool,
    emphasis: bool,
    strike: bool,
    link: bool,
    heading: Option<HeadingLevel>,
}

fn format(style: Style, code: bool) -> TextFormat {
    let (font, colour) = match (code, style.heading) {
        (true, _) => (theme::mono(12.5), theme::TEXT_CODE),
        (false, Some(HeadingLevel::H1)) => (theme::semibold(20.0), theme::TEXT_PRIMARY),
        (false, Some(HeadingLevel::H2)) => (theme::semibold(17.0), theme::TEXT_PRIMARY),
        (false, Some(_)) => (theme::semibold(15.0), theme::TEXT_PRIMARY),
        (false, None) if style.strong => (theme::semibold(theme::BODY), theme::TEXT_PRIMARY),
        (false, None) => (theme::ui_font(theme::BODY), theme::TEXT_CODE),
    };
    let mut f = TextFormat::simple(font, if style.link { theme::LINK } else { colour });
    f.italics = style.emphasis;
    if style.strike {
        f.strikethrough = Stroke::new(1.0, colour);
    }
    if style.link {
        f.underline = Stroke::new(1.0, theme::LINK.gamma_multiply(0.5));
    }
    f
}

/// Parses `text` into blocks. Also returns where each top-level block starts: (byte offset in
/// `text`, index of its first block).
fn parse(text: &str) -> (Vec<Block>, Vec<(usize, usize)>) {
    let opts = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut blocks: Vec<Block> = Vec::new();
    let mut tops = Vec::new();
    let mut cur: Option<Block> = None;
    let mut style = Style::default();
    let mut depth = 0usize;
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut quotes = 0u8;
    let mut marker: Option<String> = None;
    let mut cells = 0usize;

    let indent = |lists: &Vec<Option<u64>>, quotes: u8| (lists.len() as u8).saturating_add(quotes);
    let finish = |cur: &mut Option<Block>, blocks: &mut Vec<Block>| {
        if let Some(mut b) = cur.take() {
            if !b.code.is_empty() {
                let code = std::mem::take(&mut b.code);
                b.job.append(
                    code.trim_end_matches('\n'),
                    0.0,
                    format(Style::default(), true),
                );
            }
            if !b.job.text.is_empty() || b.kind == Kind::Rule {
                blocks.push(b);
            }
        }
    };

    for (event, range) in Parser::new_ext(text, opts).into_offset_iter() {
        let block_start = matches!(
            &event,
            Event::Start(
                Tag::Paragraph
                    | Tag::Heading { .. }
                    | Tag::BlockQuote(_)
                    | Tag::CodeBlock(_)
                    | Tag::HtmlBlock
                    | Tag::List(_)
                    | Tag::Table(_)
                    | Tag::FootnoteDefinition(_)
                    | Tag::MetadataBlock(_)
                    | Tag::DefinitionList
            ) | Event::Rule
        );
        if block_start && depth == 0 {
            tops.push((range.start, blocks.len()));
        }
        // Inline content with no block open: a tight list item's text.
        let open = |cur: &mut Option<Block>, marker: &mut Option<String>| {
            if cur.is_none() {
                *cur = Some(Block::new(
                    Kind::Text,
                    indent(&lists, quotes),
                    quotes > 0,
                    marker.take(),
                ));
            }
        };
        match event {
            Event::Start(tag) => {
                if block_start && !matches!(tag, Tag::List(_) | Tag::BlockQuote(_)) {
                    finish(&mut cur, &mut blocks);
                }
                if block_start {
                    depth += 1;
                }
                match tag {
                    Tag::Paragraph | Tag::HtmlBlock | Tag::DefinitionList => {
                        cur = Some(Block::new(
                            Kind::Text,
                            indent(&lists, quotes),
                            quotes > 0,
                            marker.take(),
                        ));
                    }
                    Tag::Heading { level, .. } => {
                        style.heading = Some(level);
                        cur = Some(Block::new(
                            Kind::Text,
                            indent(&lists, quotes),
                            quotes > 0,
                            marker.take(),
                        ));
                    }
                    Tag::CodeBlock(_) => {
                        cells = 0;
                        cur = Some(Block::new(
                            Kind::Code,
                            indent(&lists, quotes),
                            quotes > 0,
                            marker.take(),
                        ));
                    }
                    Tag::List(first) => {
                        finish(&mut cur, &mut blocks);
                        lists.push(first);
                    }
                    Tag::Item => {
                        finish(&mut cur, &mut blocks);
                        marker = Some(match lists.last_mut() {
                            Some(Some(n)) => {
                                *n += 1;
                                format!("{}.", *n - 1)
                            }
                            _ => "•".into(),
                        });
                    }
                    Tag::BlockQuote(_) => {
                        finish(&mut cur, &mut blocks);
                        quotes += 1;
                    }
                    Tag::TableRow | Tag::TableHead => {
                        cells = 0;
                        cur = Some(Block::new(
                            Kind::Code,
                            indent(&lists, quotes),
                            quotes > 0,
                            None,
                        ));
                    }
                    Tag::TableCell => {
                        open(&mut cur, &mut marker);
                        if cells > 0
                            && let Some(b) = &mut cur
                        {
                            b.job.append(" │ ", 0.0, format(style, true));
                        }
                        cells += 1;
                    }
                    Tag::Emphasis => style.emphasis = true,
                    Tag::Strong => style.strong = true,
                    Tag::Strikethrough => style.strike = true,
                    Tag::Link { .. } | Tag::Image { .. } => style.link = true,
                    _ => {}
                }
            }
            Event::End(end) => {
                let block_end = matches!(
                    end,
                    TagEnd::Paragraph
                        | TagEnd::Heading(_)
                        | TagEnd::BlockQuote(_)
                        | TagEnd::CodeBlock
                        | TagEnd::HtmlBlock
                        | TagEnd::List(_)
                        | TagEnd::Table
                        | TagEnd::FootnoteDefinition
                        | TagEnd::MetadataBlock(_)
                        | TagEnd::DefinitionList
                );
                if block_end {
                    depth = depth.saturating_sub(1);
                }
                match end {
                    TagEnd::Paragraph
                    | TagEnd::CodeBlock
                    | TagEnd::HtmlBlock
                    | TagEnd::Item
                    | TagEnd::TableRow
                    | TagEnd::TableHead => finish(&mut cur, &mut blocks),
                    TagEnd::Heading(_) => {
                        style.heading = None;
                        finish(&mut cur, &mut blocks);
                    }
                    TagEnd::List(_) => {
                        finish(&mut cur, &mut blocks);
                        lists.pop();
                    }
                    TagEnd::BlockQuote(_) => {
                        finish(&mut cur, &mut blocks);
                        quotes = quotes.saturating_sub(1);
                    }
                    TagEnd::Emphasis => style.emphasis = false,
                    TagEnd::Strong => style.strong = false,
                    TagEnd::Strikethrough => style.strike = false,
                    TagEnd::Link | TagEnd::Image => style.link = false,
                    _ => {}
                }
            }
            Event::Text(t) => {
                open(&mut cur, &mut marker);
                if let Some(b) = &mut cur {
                    if b.kind == Kind::Code && cells == 0 {
                        b.code.push_str(&t);
                    } else {
                        b.job.append(&t, 0.0, format(style, b.kind == Kind::Code));
                    }
                }
            }
            Event::Code(t) | Event::InlineMath(t) | Event::DisplayMath(t) => {
                open(&mut cur, &mut marker);
                if let Some(b) = &mut cur {
                    let mut f = format(style, true);
                    f.background = theme::BG_RAISED;
                    b.job.append(&t, 0.0, f);
                }
            }
            Event::Html(t) | Event::InlineHtml(t) => {
                open(&mut cur, &mut marker);
                if let Some(b) = &mut cur {
                    b.job
                        .append(t.trim_end_matches('\n'), 0.0, format(style, true));
                }
            }
            Event::SoftBreak => {
                if let Some(b) = &mut cur {
                    b.job.append(" ", 0.0, format(style, false));
                }
            }
            Event::HardBreak => {
                if let Some(b) = &mut cur {
                    b.job.append("\n", 0.0, format(style, false));
                }
            }
            Event::TaskListMarker(done) => {
                open(&mut cur, &mut marker);
                if let Some(b) = &mut cur {
                    b.job
                        .append(if done { "[x] " } else { "[ ] " }, 0.0, format(style, true));
                }
            }
            Event::Rule => {
                finish(&mut cur, &mut blocks);
                blocks.push(Block::new(
                    Kind::Rule,
                    indent(&lists, quotes),
                    quotes > 0,
                    None,
                ));
            }
            Event::FootnoteReference(t) => {
                open(&mut cur, &mut marker);
                if let Some(b) = &mut cur {
                    b.job.append(&format!("[{t}]"), 0.0, format(style, false));
                }
            }
        }
    }
    finish(&mut cur, &mut blocks);
    (blocks, tops)
}

/// A Markdown document shown with only its visible blocks laid out.
#[derive(Default)]
pub struct Markdown {
    source: String,
    blocks: Vec<Block>,
    /// Where each top-level block starts: (byte offset in `source`, first block index).
    tops: Vec<(usize, usize)>,
    /// Per block: the width it was laid out at and the result.
    galleys: Vec<Option<(f32, Arc<Galley>)>>,
    /// Per block: exact once laid out, estimated before.
    heights: Vec<f32>,
}

impl Markdown {
    pub fn new(text: &str) -> Self {
        let mut m = Markdown::default();
        m.push_str(text);
        m
    }

    pub fn text(&self) -> &str {
        &self.source
    }

    /// Appends streamed text. Only the last two top-level blocks are parsed again: new text
    /// can change the block it continues (and a setext underline the one before), not the
    /// ones before that.
    pub fn push_str(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let keep = self.tops.len().saturating_sub(2);
        let (from_byte, from_block) = self.tops.get(keep).copied().unwrap_or((0, 0));
        self.source.push_str(s);
        let (blocks, tops) = parse(&self.source[from_byte..]);
        self.tops.truncate(keep);
        self.tops.extend(
            tops.into_iter()
                .map(|(b, i)| (b + from_byte, i + from_block)),
        );
        self.blocks.truncate(from_block);
        self.galleys.truncate(from_block);
        self.heights.truncate(from_block);
        for b in blocks {
            self.heights.push(estimate(&b, 400.0));
            self.galleys.push(None);
            self.blocks.push(b);
        }
    }

    fn left(&self, i: usize) -> f32 {
        f32::from(self.blocks[i].indent) * INDENT
    }

    fn layout(&mut self, ui: &Ui, i: usize, width: f32) -> Arc<Galley> {
        if let Some((w, g)) = &self.galleys[i]
            && (*w - width).abs() < 0.5
        {
            return g.clone();
        }
        let b = &self.blocks[i];
        let pad = if b.kind == Kind::Code {
            2.0 * CODE_PAD
        } else {
            0.0
        };
        let mut job = b.job.clone();
        job.wrap = TextWrapping::wrap_at_width((width - self.left(i) - pad).max(40.0));
        let g = ui.fonts_mut(|f| f.layout_job(job));
        self.heights[i] = g.size().y + pad;
        self.galleys[i] = Some((width, g.clone()));
        g
    }

    /// Draws the document at the available width. Call it inside a vertical `ScrollArea`:
    /// blocks outside the clip rect are neither laid out nor drawn.
    pub fn ui(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        let gaps = GAP * self.blocks.len().saturating_sub(1) as f32;
        let total: f32 = self.heights.iter().sum::<f32>() + gaps;
        let (rect, _) = ui.allocate_exact_size(vec2(width, total), Sense::hover());
        let clip = ui.clip_rect();
        let mut y = rect.top();
        let mut moved = false;
        for i in 0..self.blocks.len() {
            let h = self.heights[i];
            if y + h >= clip.top() && y <= clip.bottom() {
                if self.blocks[i].kind == Kind::Rule {
                    self.heights[i] = 9.0;
                    let x = rect.left() + self.left(i);
                    ui.painter().hline(
                        x..=rect.right(),
                        y + 4.5,
                        Stroke::new(1.0, theme::LINE_STRONG),
                    );
                } else {
                    let g = self.layout(ui, i, width);
                    moved |= (self.heights[i] - h).abs() > 0.5;
                    self.paint(ui, i, rect, y, g);
                }
            }
            y += self.heights[i] + GAP;
        }
        if moved {
            // Exact heights replaced estimates: settle the layout on the next frame.
            ui.ctx().request_repaint();
        }
    }

    fn paint(&self, ui: &Ui, i: usize, rect: Rect, y: f32, g: Arc<Galley>) {
        let b = &self.blocks[i];
        let p = ui.painter();
        let x = rect.left() + self.left(i);
        if b.quote {
            p.vline(
                rect.left() + 4.0,
                y..=y + self.heights[i],
                Stroke::new(2.0, theme::LINE_STRONG),
            );
        }
        if let Some(m) = &b.marker {
            p.text(
                pos2(x - 6.0, y),
                egui::Align2::RIGHT_TOP,
                m,
                theme::ui_font(theme::BODY),
                theme::TEXT_MUTED,
            );
        }
        if b.kind == Kind::Code {
            let bg = Rect::from_min_size(pos2(x, y), vec2(rect.right() - x, self.heights[i]));
            p.rect_filled(bg, 6.0, theme::BG_RAISED);
            p.galley(pos2(x + CODE_PAD, y + CODE_PAD), g, Color32::PLACEHOLDER);
        } else {
            p.galley(pos2(x, y), g, Color32::PLACEHOLDER);
        }
    }
}

/// A block's height before it is laid out: its text wrapped at about 7 px per char.
fn estimate(b: &Block, width: f32) -> f32 {
    match b.kind {
        Kind::Rule => 9.0,
        Kind::Code => b.job.text.lines().count().max(1) as f32 * 17.0 + 2.0 * CODE_PAD,
        Kind::Text => {
            let per_line = (width / 7.0).max(10.0);
            b.job
                .text
                .lines()
                .map(|l| (l.chars().count() as f32 / per_line).ceil().max(1.0))
                .sum::<f32>()
                .max(1.0)
                * 18.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(m: &Markdown) -> Vec<(Kind, u8, Option<&str>, &str)> {
        m.blocks
            .iter()
            .map(|b| (b.kind, b.indent, b.marker.as_deref(), b.job.text.as_str()))
            .collect()
    }

    const DOC: &str = "# Title\n\nSome **bold** and *it* and `code` [link](x).\n\n\
        - one\n- two\n  - nested\n\n1. first\n2. second\n\n> quoted\n\n```rust\nfn main() {}\n```\n\n---\n\n\
        | a | b |\n|---|---|\n| 1 | 2 |\n";

    #[test]
    fn parses_blocks_lists_quotes_code_and_tables() {
        let m = Markdown::new(DOC);
        assert_eq!(
            kinds(&m),
            [
                (Kind::Text, 0, None, "Title"),
                (Kind::Text, 0, None, "Some bold and it and code link."),
                (Kind::Text, 1, Some("•"), "one"),
                (Kind::Text, 1, Some("•"), "two"),
                (Kind::Text, 2, Some("•"), "nested"),
                (Kind::Text, 1, Some("1."), "first"),
                (Kind::Text, 1, Some("2."), "second"),
                (Kind::Text, 1, None, "quoted"),
                (Kind::Code, 0, None, "fn main() {}"),
                (Kind::Rule, 0, None, ""),
                (Kind::Code, 0, None, "a │ b"),
                (Kind::Code, 0, None, "1 │ 2"),
            ]
        );
        assert!(m.blocks[7].quote);
    }

    /// Streaming in small pieces ends with the same blocks as parsing the whole text once.
    #[test]
    fn streaming_matches_a_full_parse() {
        let whole = Markdown::new(DOC);
        for step in [1, 3, 7, 40] {
            let mut m = Markdown::default();
            let chars: Vec<char> = DOC.chars().collect();
            for chunk in chars.chunks(step) {
                m.push_str(&chunk.iter().collect::<String>());
            }
            assert_eq!(kinds(&m), kinds(&whole), "chunks of {step}");
            assert_eq!(m.text(), DOC);
        }
    }

    fn frame(ctx: &egui::Context, m: &mut Markdown, scroll: f32) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 800.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::ScrollArea::vertical()
                .vertical_scroll_offset(scroll)
                .show(ui, |ui| m.ui(ui));
        });
        out.textures_delta.clear();
        std::hint::black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
    }

    #[test]
    fn lays_out_only_visible_blocks() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let text: String = (0..500)
            .map(|i| format!("Paragraph {i} with some words.\n\n"))
            .collect();
        let mut m = Markdown::new(&text);
        frame(&ctx, &mut m, 0.0);
        let laid = m.galleys.iter().filter(|g| g.is_some()).count();
        assert!(laid > 0 && laid < 60, "{laid} of 500 laid out");
        frame(&ctx, &mut m, 5_000.0);
        assert!(
            m.galleys[499].is_none() && m.galleys.iter().filter(|g| g.is_some()).count() > laid
        );
    }

    /// Roadmap M4 gate: 5,000 lines of Markdown under 8 ms per frame while scrolling.
    /// `cargo test --release -p atomacode bench -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn bench_markdown_5k_lines() {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        // Every block's text differs, so egui's galley cache cannot answer for a new block.
        let block = |n: usize| {
            format!(
                "## Step {n}\n\nThe agent **edited** `init{n}.luau` and ran the *tests* {n} times: \
                 see [the log](x) for run {n}, which took longer than the one before it.\n\n\
                 - first item {n} with a few words\n- second item {n}\n\n\
                 ```luau\nlocal x{n} = {n}\nreturn x{n}\n```\n\n"
            )
        };
        let mut text = String::new();
        let mut n = 0;
        while text.lines().count() < 5_000 {
            text.push_str(&block(n));
            n += 1;
        }
        // egui builds its font atlas on a context's first text: in the app that happens at
        // startup. Warm the context with an unrelated document and report that frame apart.
        let t = std::time::Instant::now();
        frame(
            &ctx,
            &mut Markdown::new("# Warm-up\n\n**bold** *it* `code`\n\n```\nx\n```\n"),
            0.0,
        );
        let cold_ms = t.elapsed().as_secs_f64() * 1000.0;
        let t = std::time::Instant::now();
        let mut m = Markdown::new(&text);
        let parse_ms = t.elapsed().as_secs_f64() * 1000.0;
        let mut ms = Vec::new();
        for k in 0..60 {
            let t = std::time::Instant::now();
            frame(&ctx, &mut m, k as f32 * 400.0);
            ms.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        // Streaming: append one block per frame at the end.
        let mut stream = Vec::new();
        for k in 0..30 {
            let t = std::time::Instant::now();
            m.push_str(&block(n + k));
            // The real bottom, so the new block is in view and gets laid out.
            let bottom = m.heights.iter().sum::<f32>() + GAP * m.blocks.len() as f32 - 700.0;
            let before = m.galleys.iter().filter(|g| g.is_some()).count();
            frame(&ctx, &mut m, bottom);
            stream.push(t.elapsed().as_secs_f64() * 1000.0);
            assert!(
                m.galleys.iter().filter(|g| g.is_some()).count() > before,
                "laid out"
            );
        }
        let stats = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            (v[v.len() / 2], v[v.len() - 1])
        };
        let (med, max) = stats(&mut ms);
        let (smed, smax) = stats(&mut stream);
        println!(
            "markdown {} lines, {} blocks: parse {parse_ms:.1} ms; scrolling median {med:.2} ms, \
             max {max:.2} ms; streaming median {smed:.2} ms, max {smax:.2} ms; the context's \
             first frame (font atlas) {cold_ms:.1} ms",
            text.lines().count(),
            m.blocks.len()
        );
        assert!(max < 8.0 && smax < 8.0, "the 8 ms gate");
    }
}
