//! Markdown views (ADR 0009 decision 7) for agent transcripts (M5) and hovers (M6).
//!
//! The text is parsed by `pulldown-cmark` into blocks (paragraphs, headings, code, list items,
//! table rows, rules). Each block is laid out once per width, and only blocks inside the clip
//! rect are laid out or drawn; the rest count with an estimated height. Appending text (an
//! agent streaming) re-parses only the last two top-level blocks.
//!
//! A *rich* view ([`Markdown::rich`], ADR 0020 decision 13) is for a document a person
//! chose to read, an extension's README: its pictures are shown, its links open in the
//! browser, and its HTML is read for its text and its pictures. An agent's message and a
//! hover stay plain: nothing in them is fetched or opened.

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
    /// A picture on a line of its own (a rich view only).
    Image,
}

/// A picture a rich view asks its owner for, by the address the document gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picture {
    Loading,
    /// The texture and its size in points.
    Ready(egui::TextureId, egui::Vec2),
    /// It can't be shown: the document's own words for it are shown.
    Failed,
}

/// A picture in a document.
#[derive(Clone, Debug, PartialEq)]
struct Image {
    url: String,
    alt: String,
    /// The width its HTML asks for, in points.
    width: Option<f32>,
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
    /// The picture of an `Image` block.
    image: Option<Image>,
    /// A rich view's links: the chars of `job.text` each covers, and where it goes.
    links: Vec<(std::ops::Range<usize>, String)>,
    /// A heading's level, 1 to 6.
    heading: Option<u8>,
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
            image: None,
            links: Vec::new(),
            heading: None,
        }
    }
}

/// A heading's anchor as GitHub makes it: lower case, spaces as `-`, and only letters,
/// digits, `-` and `_` kept (`An extension's page` is `an-extensions-page`).
pub fn slug(heading: &str) -> String {
    heading
        .trim()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// A piece of the HTML inside a document.
#[derive(Debug, PartialEq)]
enum Bit {
    Text(String),
    Image(Image),
    /// The end of a line or of a block.
    Break,
}

/// The value of attribute `name` in the inside of an HTML tag.
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    loop {
        let at = from + lower[from..].find(name)?;
        let after = at + name.len();
        let starts_word = at > 0 && lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = tag[after..].trim_start();
        if !starts_word || !rest.starts_with('=') {
            from = after;
            continue;
        }
        let value = rest[1..].trim_start();
        return Some(match value.chars().next()? {
            q @ ('"' | '\'') => value[1..].split(q).next()?.to_owned(),
            _ => value.split_ascii_whitespace().next()?.to_owned(),
        });
    }
}

/// The text, pictures and line ends in a run of HTML, for a rich view: every other tag is
/// dropped, and nothing in it is run. `in_comment` carries an open `<!--` to the next run.
fn html_bits(html: &str, in_comment: &mut bool) -> Vec<Bit> {
    let mut out = Vec::new();
    let mut text = String::new();
    let flush = |text: &mut String, out: &mut Vec<Bit>| {
        let plain = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let lead = text.starts_with(char::is_whitespace) && !plain.is_empty();
        let trail = text.ends_with(char::is_whitespace) && !plain.is_empty();
        text.clear();
        if !plain.is_empty() {
            let mut s = plain;
            for (from, to) in [
                ("&lt;", "<"),
                ("&gt;", ">"),
                ("&quot;", "\""),
                ("&#39;", "'"),
                ("&apos;", "'"),
                ("&nbsp;", " "),
                ("&amp;", "&"),
            ] {
                s = s.replace(from, to);
            }
            let pad = |on: bool| if on { " " } else { "" };
            out.push(Bit::Text(format!("{}{s}{}", pad(lead), pad(trail))));
        }
    };
    let mut rest = html;
    loop {
        if *in_comment {
            let Some(end) = rest.find("-->") else { break };
            rest = &rest[end + 3..];
            *in_comment = false;
            continue;
        }
        let Some(lt) = rest.find('<') else {
            text.push_str(rest);
            break;
        };
        text.push_str(&rest[..lt]);
        rest = &rest[lt..];
        if rest.starts_with("<!--") {
            *in_comment = true;
            rest = &rest[4..];
            continue;
        }
        // A `<` that opens no tag is text.
        let Some(gt) = rest.find('>') else {
            text.push_str(rest);
            break;
        };
        let tag = &rest[1..gt];
        rest = &rest[gt + 1..];
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        match name.as_str() {
            "img" => {
                flush(&mut text, &mut out);
                if let Some(url) = attr(tag, "src").filter(|u| !u.is_empty()) {
                    out.push(Bit::Image(Image {
                        url,
                        alt: attr(tag, "alt").unwrap_or_default(),
                        width: attr(tag, "width")
                            .and_then(|w| w.trim_end_matches("px").parse().ok()),
                    }));
                }
            }
            "br" | "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "tr" | "ul"
            | "ol" | "table" | "center" | "details" | "summary" | "blockquote" => {
                flush(&mut text, &mut out);
                out.push(Bit::Break);
            }
            _ => {}
        }
    }
    flush(&mut text, &mut out);
    out
}

/// A picture that is a badge: a small status image from a badge service, which a rich view
/// leaves out with no word. A README's header often has a row of them; one per line would
/// push its text down.
fn is_badge(url: &str) -> bool {
    let lower = url.to_lowercase();
    [
        "shields.io",
        "badgen.net",
        "badge.fury.io",
        "vsmarketplacebadges",
        "/badge",
        "badges/",
    ]
    .iter()
    .any(|b| lower.contains(b))
}

/// An address a browser takes.
fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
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
        (true, _) => (theme::mono(12.5), theme::TEXT_CODE()),
        (false, Some(HeadingLevel::H1)) => (theme::semibold(20.0), theme::TEXT_PRIMARY()),
        (false, Some(HeadingLevel::H2)) => (theme::semibold(17.0), theme::TEXT_PRIMARY()),
        (false, Some(_)) => (theme::semibold(15.0), theme::TEXT_PRIMARY()),
        (false, None) if style.strong => (theme::semibold(theme::BODY), theme::TEXT_PRIMARY()),
        (false, None) => (theme::ui_font(theme::BODY), theme::TEXT_CODE()),
    };
    let mut f = TextFormat::simple(font, if style.link { theme::LINK() } else { colour });
    f.italics = style.emphasis;
    if style.strike {
        f.strikethrough = Stroke::new(1.0, colour);
    }
    if style.link {
        f.underline = Stroke::new(1.0, theme::LINK().gamma_multiply(0.5));
    }
    f
}

/// Parses `text` into blocks. Also returns where each top-level block starts: (byte offset in
/// `text`, index of its first block). `rich` keeps pictures and links and reads HTML.
/// `local` keeps a rich view's links that aren't to the web too, for its owner to follow.
fn parse(text: &str, rich: bool, local: bool) -> (Vec<Block>, Vec<(usize, usize)>) {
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
    // A rich view's open link (the char it starts at, and where it goes), the picture whose
    // words are being read, and an HTML comment left open.
    let mut link: Option<(usize, String)> = None;
    let mut picture: Option<Image> = None;
    let mut in_comment = false;
    let chars = |b: &Option<Block>| b.as_ref().map_or(0, |b| b.job.text.chars().count());
    let image_block = |image: Image, indent: u8, quote: bool| Block {
        image: Some(image),
        ..Block::new(Kind::Image, indent, quote, None)
    };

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
            // A paragraph that held only badges has nothing but the spaces between them.
            let empty = match b.kind {
                Kind::Text => b.job.text.trim().is_empty(),
                _ => b.job.text.is_empty(),
            };
            if !empty || b.kind == Kind::Rule {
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
        let html_block = matches!(&event, Event::Html(_));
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
                        cur = Some(Block {
                            heading: Some(level as u8),
                            ..Block::new(
                                Kind::Text,
                                indent(&lists, quotes),
                                quotes > 0,
                                marker.take(),
                            )
                        });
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
                    Tag::Image { dest_url, .. } if rich => {
                        picture = Some(Image {
                            url: dest_url.to_string(),
                            alt: String::new(),
                            width: None,
                        });
                    }
                    Tag::Link { dest_url, .. } if rich => {
                        style.link = true;
                        link = Some((chars(&cur), dest_url.to_string()));
                    }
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
                    TagEnd::Image if rich => {
                        // On a line of its own; a badge is left out.
                        if let Some(image) = picture.take().filter(|i| !is_badge(&i.url)) {
                            finish(&mut cur, &mut blocks);
                            blocks.push(image_block(image, indent(&lists, quotes), quotes > 0));
                        }
                    }
                    TagEnd::Link if rich => {
                        style.link = false;
                        // Only an address a browser takes; a place inside the document
                        // or its repository is not one, unless the owner follows those.
                        if let (Some((from, url)), Some(b)) = (link.take(), &mut cur)
                            && (local || is_web(&url))
                        {
                            let to = b.job.text.chars().count();
                            b.links.push((from.min(to)..to, url));
                        }
                    }
                    TagEnd::Link | TagEnd::Image => style.link = false,
                    _ => {}
                }
            }
            // A picture's own words are kept for when it can't be shown.
            Event::Text(t) if picture.is_some() => {
                if let Some(p) = &mut picture {
                    p.alt.push_str(&t);
                }
            }
            Event::Html(t) | Event::InlineHtml(t) if rich => {
                for bit in html_bits(&t, &mut in_comment) {
                    match bit {
                        Bit::Text(s) => {
                            open(&mut cur, &mut marker);
                            if let Some(b) = &mut cur {
                                b.job.append(&s, 0.0, format(style, false));
                            }
                        }
                        Bit::Image(image) => {
                            if !is_badge(&image.url) {
                                finish(&mut cur, &mut blocks);
                                blocks.push(image_block(image, indent(&lists, quotes), quotes > 0));
                            }
                        }
                        Bit::Break if html_block => finish(&mut cur, &mut blocks),
                        Bit::Break => {
                            if let Some(b) = &mut cur {
                                b.job.append("\n", 0.0, format(style, false));
                            }
                        }
                    }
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
                    f.background = theme::BG_RAISED();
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
    /// Pictures are shown, links open, and HTML is read ([`Markdown::rich`]).
    rich: bool,
    /// Links that aren't to the web are kept, and a click on one is handed to the owner
    /// ([`Markdown::with_local_links`]).
    local: bool,
    /// A local link clicked, until the owner takes it.
    followed: Option<String>,
    /// The block to scroll to the top of the view on the next draw.
    jump: Option<usize>,
    /// The print the blocks' colours are from (`theme::generation`), once drawn.
    generation: Option<u64>,
}

impl Markdown {
    pub fn new(text: &str) -> Self {
        let mut m = Markdown::default();
        m.push_str(text);
        m
    }

    /// A document a person chose to read, such as an extension's README: with its pictures
    /// ([`Markdown::ui_with`] asks for them), links that open in the browser, and its HTML
    /// read for its text and pictures.
    pub fn rich(text: &str) -> Self {
        let mut m = Markdown {
            rich: true,
            ..Default::default()
        };
        m.push_str(text);
        m
    }

    /// A rich view whose links to its own headings and to the pages beside it are kept: a
    /// click on one is handed to the owner ([`Markdown::take_followed`]), not the browser.
    pub fn with_local_links(text: &str) -> Self {
        let mut m = Markdown {
            rich: true,
            local: true,
            ..Default::default()
        };
        m.push_str(text);
        m
    }

    pub fn text(&self) -> &str {
        &self.source
    }

    /// The headings, in order: their block, level (1 to 6) and text.
    pub fn headings(&self) -> impl Iterator<Item = (usize, u8, &str)> {
        let blocks = self.blocks.iter().enumerate();
        blocks.filter_map(|(i, b)| Some((i, b.heading?, b.job.text.as_str())))
    }

    /// The block of the heading whose anchor ([`slug`]) is `anchor`.
    pub fn anchor(&self, anchor: &str) -> Option<usize> {
        let mut headings = self.headings();
        headings
            .find(|(_, _, text)| slug(text) == anchor)
            .map(|(i, ..)| i)
    }

    /// Scrolls block `block` (a heading from [`Markdown::headings`]) to the top of the view
    /// on the next draw.
    pub fn jump_to(&mut self, block: usize) {
        self.jump = Some(block);
    }

    /// The local link clicked since the last call ([`Markdown::with_local_links`]).
    pub fn take_followed(&mut self) -> Option<String> {
        self.followed.take()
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
        let (blocks, tops) = parse(&self.source[from_byte..], self.rich, self.local);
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
        self.ui_with(ui, &mut |_| Picture::Failed);
    }

    /// [`Markdown::ui`] for a rich view: `picture` is asked for each picture that comes
    /// into view, by the address the document gives it.
    pub fn ui_with(&mut self, ui: &mut Ui, picture: &mut dyn FnMut(&str) -> Picture) {
        let now = theme::generation(ui.ctx());
        if self.generation.is_some_and(|g| g != now) {
            // The print or the fonts changed: every block again, in their colours.
            let source = std::mem::take(&mut self.source);
            *self = Markdown {
                rich: self.rich,
                local: self.local,
                jump: self.jump,
                ..Default::default()
            };
            self.push_str(&source);
        }
        self.generation = Some(now);
        let width = ui.available_width();
        let jump = self.jump.take().filter(|&j| j < self.blocks.len());
        if let Some(j) = jump {
            // The blocks above it at their real heights, so it lands where it is.
            for i in 0..j {
                if matches!(self.blocks[i].kind, Kind::Text | Kind::Code) {
                    self.layout(ui, i, width);
                }
            }
        }
        let gaps = GAP * self.blocks.len().saturating_sub(1) as f32;
        let total: f32 = self.heights.iter().sum::<f32>() + gaps;
        let (rect, _) = ui.allocate_exact_size(vec2(width, total), Sense::hover());
        if let Some(j) = jump {
            let top = rect.top() + self.heights[..j].iter().sum::<f32>() + GAP * j as f32;
            let at = Rect::from_min_size(pos2(rect.left(), top), vec2(width, self.heights[j]));
            let now = egui::style::ScrollAnimation::none();
            ui.scroll_to_rect_animation(at, Some(egui::Align::Min), now);
        }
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
                        Stroke::new(1.0, theme::LINE_STRONG()),
                    );
                } else if let Some(image) = &self.blocks[i].image {
                    let x = rect.left() + self.left(i);
                    self.heights[i] =
                        paint_image(ui, image, picture(&image.url), x, y, rect.right());
                    moved |= (self.heights[i] - h).abs() > 0.5;
                } else {
                    let g = self.layout(ui, i, width);
                    moved |= (self.heights[i] - h).abs() > 0.5;
                    self.paint(ui, i, rect, y, g.clone());
                    if self.rich {
                        self.read_aloud(ui, i, rect, y);
                    }
                    if let Some(url) = self.links(ui, i, rect, y, &g) {
                        self.followed = Some(url);
                    }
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
                Stroke::new(2.0, theme::LINE_STRONG()),
            );
        }
        if let Some(m) = &b.marker {
            p.text(
                pos2(x - 6.0, y),
                egui::Align2::RIGHT_TOP,
                m,
                theme::ui_font(theme::BODY),
                theme::TEXT_MUTED(),
            );
        }
        if b.kind == Kind::Code {
            let bg = Rect::from_min_size(pos2(x, y), vec2(rect.right() - x, self.heights[i]));
            p.rect_filled(bg, 0.0, theme::BG_RAISED());
            p.galley(pos2(x + CODE_PAD, y + CODE_PAD), g, Color32::PLACEHOLDER);
        } else {
            p.galley(pos2(x, y), g, Color32::PLACEHOLDER);
        }
    }

    /// Gives a rich view's block `i` to screen readers: its text, as a heading or a label.
    fn read_aloud(&self, ui: &Ui, i: usize, rect: Rect, y: f32) {
        let b = &self.blocks[i];
        let area = Rect::from_min_size(
            pos2(rect.left() + self.left(i), y),
            vec2(rect.width() - self.left(i), self.heights[i]),
        );
        let resp = ui.interact(area, ui.scope_id().with(("block", i)), Sense::hover());
        let role = if b.heading.is_some() {
            egui::Role::Heading
        } else {
            egui::Role::Label
        };
        resp.widget_info(|| egui::WidgetInfo::labeled(role, true, b.job.text.as_str()));
    }

    /// A rich view's links in block `i`: the hand and the address over one. A click opens a
    /// web link in the browser, and returns any other one (kept only with local links).
    fn links(&self, ui: &Ui, i: usize, rect: Rect, y: f32, g: &Galley) -> Option<String> {
        let b = &self.blocks[i];
        if b.links.is_empty() {
            return None;
        }
        let pad = if b.kind == Kind::Code { CODE_PAD } else { 0.0 };
        let origin = pos2(rect.left() + self.left(i) + pad, y + pad);
        let area = Rect::from_min_size(origin, g.size());
        let resp = ui.interact(area, ui.scope_id().with(("link", i)), Sense::click());
        let at = resp.hover_pos()?;
        let cursor = g.cursor_from_pos(at - origin);
        // The nearest char is not under the pointer past the end of a line.
        let near = g.pos_from_cursor(cursor).translate(origin.to_vec2());
        if (near.center().x - at.x).abs() > 12.0 {
            return None;
        }
        let (_, url) = b
            .links
            .iter()
            .find(|(chars, _)| chars.contains(&cursor.index.0))?;
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        let mut followed = None;
        if resp.clicked() {
            if is_web(url) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            } else {
                followed = Some(url.clone());
            }
        }
        resp.on_hover_text(url);
        followed
    }
}

/// Draws a picture at (`x`, `y`), no wider than to `right`, and returns the height it
/// takes. While it loads, and when it can't be shown, a line of small text stands for it.
fn paint_image(ui: &Ui, image: &Image, picture: Picture, x: f32, y: f32, right: f32) -> f32 {
    let (texture, size) = match picture {
        Picture::Ready(texture, size) if size.x >= 1.0 && size.y >= 1.0 => (texture, size),
        other => {
            let words = if image.alt.trim().is_empty() {
                image.url.as_str()
            } else {
                image.alt.trim()
            };
            let text = match other {
                Picture::Loading => format!("Loading the picture: {words}"),
                _ => format!("Picture: {words}"),
            };
            let job = LayoutJob::simple_singleline(
                text,
                theme::ui_font(theme::SMALL),
                theme::TEXT_MUTED(),
            );
            let g = ui.fonts_mut(|f| f.layout_job(job));
            let clip = Rect::from_min_max(pos2(x, y), pos2(right, y + IMAGE_LINE));
            ui.painter()
                .with_clip_rect(clip.intersect(ui.clip_rect()))
                .galley(pos2(x, y), g, Color32::PLACEHOLDER);
            return IMAGE_LINE;
        }
    };
    // Its own size, or the width its HTML asks for; never wider than the page.
    let w = image.width.unwrap_or(size.x).min(right - x).max(1.0);
    let h = w * size.y / size.x;
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let at = Rect::from_min_size(pos2(x, y), vec2(w, h));
    ui.painter().image(texture, at, uv, Color32::WHITE);
    h
}

/// The height of the line that stands for a picture not shown.
const IMAGE_LINE: f32 = 18.0;

/// A block's height before it is laid out: its text wrapped at about 7 px per char.
fn estimate(b: &Block, width: f32) -> f32 {
    match b.kind {
        Kind::Rule => 9.0,
        Kind::Image => IMAGE_LINE,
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

    /// A rich view (an extension's README): pictures on lines of their own, badges left out,
    /// links that know where they go, and HTML read for its text and pictures. A plain view
    /// of the same text keeps no picture and no link.
    #[test]
    fn a_rich_view_keeps_pictures_and_links_and_reads_html() {
        let doc = "<p align=\"center\">\n  <img src=\"https://x.example/logo.png\" alt=\"Toy logo\" width=\"128\">\n</p>\n\n\
            # Toy\n\n\
            [![Build](https://img.shields.io/badge/build-ok-green)](https://ci.example/toy) \
            ![count](https://badgen.net/count.svg)\n\n\
            See the [docs](https://toy.example/docs) and the [notes](./NOTES.md).\n\n\
            ![The editor](images/shot.png)\n\nAfter.\n\n\
            <!-- a comment\nover two lines -->\n\n\
            <b>Bold</b> &amp; <a href=\"https://toy.example\">a link</a><br>next line\n";
        let m = Markdown::rich(doc);
        // A block's kind and text, and its picture's address, words and width.
        type Row<'a> = (Kind, &'a str, Option<(&'a str, &'a str, Option<f32>)>);
        let got: Vec<Row> = m
            .blocks
            .iter()
            .map(|b| {
                let image = b.image.as_ref();
                let image = image.map(|i| (i.url.as_str(), i.alt.as_str(), i.width));
                (b.kind, b.job.text.as_str(), image)
            })
            .collect();
        assert_eq!(
            got,
            [
                (
                    Kind::Image,
                    "",
                    Some(("https://x.example/logo.png", "Toy logo", Some(128.0)))
                ),
                (Kind::Text, "Toy", None),
                (Kind::Text, "See the docs and the notes.", None),
                (
                    Kind::Image,
                    "",
                    Some(("images/shot.png", "The editor", None))
                ),
                (Kind::Text, "After.", None),
                (Kind::Text, "Bold & a link\nnext line", None),
            ]
        );
        // A link to the web is kept with the chars it covers; one into the repository is not.
        assert_eq!(
            m.blocks[2].links,
            [(8..12, "https://toy.example/docs".to_owned())]
        );
        // The same text, plain: the pictures' words are text, and nothing is a link.
        let plain = Markdown::new(doc);
        assert!(
            plain
                .blocks
                .iter()
                .all(|b| b.image.is_none() && b.links.is_empty())
        );
        assert!(
            plain
                .blocks
                .iter()
                .any(|b| b.job.text.contains("The editor"))
        );

        // The HTML reader alone.
        let mut open = false;
        assert_eq!(
            html_bits("a <IMG SRC='x.png' alt=two&nbsp;words> b<br/>c", &mut open),
            [
                Bit::Text("a ".into()),
                Bit::Image(Image {
                    url: "x.png".into(),
                    alt: "two&nbsp;words".into(),
                    width: None
                }),
                Bit::Text(" b".into()),
                Bit::Break,
                Bit::Text("c".into()),
            ]
        );
        assert_eq!(
            html_bits("x <!-- hidden", &mut open),
            [Bit::Text("x ".into())]
        );
        assert!(open, "the comment is still open");
        assert_eq!(
            html_bits("still --> y", &mut open),
            [Bit::Text(" y".into())]
        );
        assert_eq!(html_bits("1 < 2", &mut open), [Bit::Text("1 < 2".into())]);
        assert_eq!(
            attr("img data-src=\"no\" src=\"yes\"", "src").as_deref(),
            Some("yes")
        );
        for badge in [
            "https://img.shields.io/npm/v/x",
            "https://vsmarketplacebadges.dev/version/a.b.svg",
            "https://github.com/a/b/actions/workflows/ci.yml/badge.svg",
        ] {
            assert!(is_badge(badge), "{badge}");
        }
        assert!(!is_badge("https://x.example/shot.png"));
        assert!(
            !is_badge("https://x.example/diagram.svg"),
            "an SVG is a picture now"
        );
    }

    /// A rich view asks for the pictures in view only, and takes each one's height from it.
    #[test]
    fn a_rich_view_asks_for_the_pictures_in_view() {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let filler: String = (0..200).map(|i| format!("Paragraph {i}.\n\n")).collect();
        let mut m = Markdown::rich(&format!("![top](a.png)\n\n{filler}![far](b.png)\n"));
        let mut asked: Vec<String> = Vec::new();
        let mut draw = |m: &mut Markdown, ready: bool| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 800.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    m.ui_with(ui, &mut |url| {
                        asked.push(url.to_owned());
                        if ready {
                            Picture::Ready(egui::TextureId::default(), vec2(1200.0, 600.0))
                        } else {
                            Picture::Loading
                        }
                    });
                });
            });
            out.textures_delta.clear();
        };
        draw(&mut m, false);
        assert_eq!(
            m.heights[0], IMAGE_LINE,
            "a line stands for it while it loads"
        );
        draw(&mut m, true);
        // No wider than the page (600, less the scroll bar), with its proportions.
        assert!((290.0..=300.0).contains(&m.heights[0]), "{}", m.heights[0]);
        assert!(asked.iter().all(|a| a == "a.png"), "{asked:?}");
    }

    /// A change of print (`theme::choose`) lays every block out again, in the new colours,
    /// with the same text; a rich view stays rich.
    #[test]
    fn a_change_of_print_lays_the_blocks_out_again() {
        let ctx = egui::Context::default();
        theme::choose(&ctx, false);
        let mut m = Markdown::rich("# Title\n\nSome **bold** text.\n\n![p](a.png)\n");
        let before = kinds(&m)
            .into_iter()
            .map(|(k, i, mk, t)| (k, i, mk.map(str::to_owned), t.to_owned()))
            .collect::<Vec<_>>();
        let draw = |m: &mut Markdown| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                m.ui_with(ui, &mut |_| Picture::Failed);
            });
            out.textures_delta.clear();
        };
        draw(&mut m);
        let seen = m.generation.expect("drawn");
        assert_eq!(seen, theme::generation(&ctx));
        // The same print chosen again still counts: it may have new fonts.
        theme::choose(&ctx, false);
        draw(&mut m);
        assert_eq!(m.generation, Some(seen + 1), "laid out again");
        let after: Vec<_> = kinds(&m)
            .into_iter()
            .map(|(k, i, mk, t)| (k, i, mk.map(str::to_owned), t.to_owned()))
            .collect();
        assert_eq!(after, before);
        assert!(m.rich && m.blocks.iter().any(|b| b.image.is_some()));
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
        theme::choose(&ctx, false);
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
        theme::choose(&ctx, false);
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
