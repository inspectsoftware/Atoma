//! The Open VSX registry (ADR 0020 decisions 5 and 13): searching it, installing from it,
//! and an extension's page: its details, its README and the pictures in it.
//!
//! Requests go through the system's `curl` (as ADR 0012 decision 9 does), off the UI
//! thread. Those to open-vsx.org are at least 400 ms apart, whichever thread makes them:
//! Open VSX allows under 3 requests a second. Nothing is asked until the Extensions view
//! searches, installs or shows a page. The Microsoft Marketplace is never contacted.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::ext::Gift;
use crate::markdown::Picture;
use crate::vsix::Installed;

const SITE: &str = "https://open-vsx.org/";
const API: &str = "https://open-vsx.org/api";
/// The least time between two requests to the registry.
const GAP: Duration = Duration::from_millis(400);
/// Search results asked for at once.
const PAGE: usize = 30;
/// Most bytes of a JSON answer, of a README or a changelog, and of one picture.
const MAX_JSON: u64 = 8 << 20;
const MAX_TEXT: u64 = 1 << 20;
const MAX_PICTURE: u64 = 8 << 20;
/// Most bytes of an extension's download.
const MAX_DOWNLOAD: u64 = 512 << 20;
/// A picture wider or taller than this is not decoded, and one decoded is shown no larger
/// than `SHOWN`: a README's screenshot, not a poster.
const MAX_SIDE: u32 = 6000;
const SHOWN: (u32, u32) = (1200, 2400);
/// The pictures kept at once, and their bytes as textures. Past either, all are let go and
/// those on screen load again.
const MAX_PICTURES: usize = 128;
const MAX_PICTURE_BYTES: usize = 192 << 20;
/// An animation keeps at most this many frames, and its frames at most this many bytes.
const MAX_FRAMES: usize = 300;
const MAX_ANIMATION_BYTES: usize = 64 << 20;
/// A frame's delay under this is read as 100 ms, as browsers do.
const MIN_DELAY: Duration = Duration::from_millis(20);

/// One search result.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub namespace: String,
    pub name: String,
    pub version: String,
    pub title: String,
    pub description: String,
    pub downloads: u64,
    /// Its namespace has a verified owner on Open VSX.
    pub verified: bool,
    pub deprecated: bool,
    /// Where its icon is, when it has one.
    pub icon: Option<String>,
}

impl Found {
    /// `namespace.name`, as an installed extension's id.
    pub fn id(&self) -> String {
        format!("{}.{}", self.namespace, self.name)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawFound {
    namespace: String,
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    download_count: u64,
    #[serde(default)]
    verified: bool,
    #[serde(default)]
    deprecated: bool,
    #[serde(default)]
    files: RawFiles,
}

/// The addresses of an extension's files, of which a page uses these.
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawFiles {
    icon: Option<String>,
    readme: Option<String>,
    changelog: Option<String>,
    manifest: Option<String>,
}

/// An address the registry gave, if it is one curl may be given: `https`, and no option.
fn web(url: Option<String>) -> Option<String> {
    url.filter(|u| {
        u.starts_with("https://") && !u.contains(|c: char| c.is_whitespace() || c.is_control())
    })
}

impl RawFound {
    fn found(self) -> Found {
        Found {
            title: if self.display_name.is_empty() {
                self.name.clone()
            } else {
                self.display_name
            },
            namespace: self.namespace,
            name: self.name,
            version: self.version,
            description: self.description,
            downloads: self.download_count,
            verified: self.verified,
            deprecated: self.deprecated,
            icon: web(self.files.icon),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSearch {
    #[serde(default)]
    extensions: Vec<RawFound>,
    #[serde(default)]
    total_size: u64,
}

/// A search's outcome: the results, and how many the registry has in all.
pub type Results = Result<(Vec<Found>, u64), String>;

/// Reads a search answer.
pub fn parse_search(json: &str) -> Results {
    let raw: RawSearch = serde_json::from_str(json)
        .map_err(|e| format!("Open VSX sent an answer Atoma Code can't read: {e}"))?;
    let found = raw.extensions.into_iter().map(RawFound::found).collect();
    Ok((found, raw.total_size))
}

/// An extension's page as Open VSX gives it (ADR 0020 decision 13).
#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    /// The registry's newest word on what a search result holds.
    pub found: Found,
    pub licence: String,
    /// The day this version was published, as `2026-11-14`.
    pub updated: String,
    /// The average of its ratings, and how many there are.
    pub rating: Option<(f32, u64)>,
    /// Its repository, home page and issues, by name.
    pub links: Vec<(&'static str, String)>,
    /// Its README and its changelog, as Markdown, and what its manifest gives. Filled from
    /// the files below, once they are fetched.
    pub readme: Option<String>,
    pub changelog: Option<String>,
    pub gives: Vec<Gift>,
    /// The picture key of its icon.
    pub icon: Option<String>,
    /// Where its README, its changelog and its `package.json` are.
    files: [Option<String>; 3],
}

/// Reads an extension's metadata (`GET /api/{namespace}/{name}`). Its files are not
/// fetched yet.
pub fn parse_details(metadata: &str) -> Result<Details, String> {
    let unreadable =
        |e: serde_json::Error| format!("Open VSX sent an answer Atoma Code can't read: {e}");
    let v: serde_json::Value = serde_json::from_str(metadata).map_err(unreadable)?;
    let raw: RawFound = serde_json::from_value(v.clone()).map_err(unreadable)?;
    let files: RawFiles = serde_json::from_value(v["files"].clone()).unwrap_or_default();
    let rating = v["averageRating"].as_f64().zip(v["reviewCount"].as_u64());
    Ok(Details {
        icon: web(files.icon),
        files: [web(files.readme), web(files.changelog), web(files.manifest)],
        found: raw.found(),
        licence: v["license"].as_str().unwrap_or_default().to_owned(),
        updated: v["timestamp"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(10)
            .collect(),
        rating: rating
            .filter(|r| r.1 > 0)
            .map(|(stars, by)| (stars as f32, by)),
        links: crate::ext::links(&v),
        readme: None,
        changelog: None,
        gives: Vec::new(),
    })
}

/// The registry's name for this machine's kind of build.
fn platform() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "aarch64") => "win32-arm64",
        ("windows", _) => "win32-x64",
        ("macos", "aarch64") => "darwin-arm64",
        ("macos", _) => "darwin-x64",
        (_, "aarch64") => "linux-arm64",
        _ => "linux-x64",
    }
}

/// The `.vsix` to download, from an extension's metadata. The universal build first:
/// AtomaCode runs nothing from an extension, so a platform build only adds programs it
/// won't use. Then this platform's build, then whatever the registry calls the default.
pub fn download_url(metadata: &str) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_str(metadata)
        .map_err(|e| format!("Open VSX sent an answer Atoma Code can't read: {e}"))?;
    let url = [
        &v["downloads"]["universal"],
        &v["downloads"][platform()],
        &v["files"]["download"],
    ]
    .into_iter()
    .find_map(|u| u.as_str())
    .ok_or("Open VSX lists no download for it")?;
    // It becomes a curl argument: it must be a web address, never an option.
    if !url.starts_with("https://") || url.contains(char::is_whitespace) {
        return Err("Open VSX gave a download address Atoma Code won't use".to_owned());
    }
    Ok(url.to_owned())
}

/// `text` as part of a URL: everything but letters, digits and `-._~` is percent-encoded.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn search_url(query: &str) -> String {
    format!(
        "{API}/-/search?query={}&size={PAGE}&sortBy=relevance",
        encode(query)
    )
}

/// The names in a registry address may only be what Open VSX allows in them.
fn metadata_url(namespace: &str, name: &str) -> Result<String, String> {
    let plain = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    if plain(namespace) && plain(name) {
        Ok(format!("{API}/{namespace}/{name}"))
    } else {
        Err(format!("{namespace}.{name} isn't a name Open VSX uses"))
    }
}

/// Waits for this thread's turn to ask the registry: [`GAP`] after the request before it,
/// whichever thread made that one.
fn turn() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(wait) = last.and_then(|t| GAP.checked_sub(t.elapsed())) {
        std::thread::sleep(wait);
    }
    *last = Some(Instant::now());
}

/// Fetches `url` with curl: into `to`, or as text when `to` is `None`. Blocks.
fn fetch(url: &str, to: Option<&Path>) -> Result<String, String> {
    let max = if to.is_some() { MAX_DOWNLOAD } else { MAX_JSON };
    fetch_bytes(url, to, max).map(|body| String::from_utf8_lossy(&body).into_owned())
}

/// Fetches `url` with curl, at most `max` bytes of it: into `to`, or as the bytes when `to`
/// is `None`. Blocks. A request to the registry waits for its [`turn`].
fn fetch_bytes(url: &str, to: Option<&Path>, max: u64) -> Result<Vec<u8>, String> {
    // It becomes a curl argument: a web address, never an option or a file.
    if !url.starts_with("https://") || url.contains(|c: char| c.is_whitespace() || c.is_control()) {
        return Err("it is not an https address".to_owned());
    }
    if url.starts_with(SITE) {
        turn();
    }
    let mut cmd = crate::proc::command("curl")
        .map_err(|_| "curl was not found on PATH, so Open VSX can't be reached.".to_owned())?;
    // HTTPS only, redirects too (downloads move to openvsx.eclipsecontent.org). A stalled
    // connection fails after 30 s under 1 KB/s.
    cmd.args(["-fsSL", "--proto", "=https", "--proto-redir", "=https"])
        .args(["--retry", "1", "--connect-timeout", "20"])
        .args(["--speed-limit", "1024", "--speed-time", "30"])
        .args(["--max-filesize", &max.to_string()]);
    match to {
        Some(path) => cmd.arg("-o").arg(path).stdout(std::process::Stdio::null()),
        None => cmd.stdout(std::process::Stdio::piped()),
    };
    cmd.arg(url)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut p = crate::proc::Proc::spawn(cmd).map_err(|e| format!("Couldn't run curl: {e}"))?;
    let mut body = Vec::new();
    if let Some(out) = p.child().stdout.take() {
        let _ = out.take(max).read_to_end(&mut body);
    }
    let mut err = String::new();
    if let Some(mut s) = p.child().stderr.take() {
        let _ = s.read_to_string(&mut err);
    }
    if p.child().wait().is_ok_and(|s| s.success()) {
        Ok(body)
    } else {
        let line = err.trim().lines().next().unwrap_or("curl failed");
        Err(format!("Open VSX couldn't be reached: {line}"))
    }
}

/// Downloads the newest build of `namespace.name` and installs it into `dir`.
fn install(namespace: &str, name: &str, dir: &Path) -> Result<Installed, String> {
    let metadata = fetch(&metadata_url(namespace, name)?, None)?;
    let url = download_url(&metadata)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    // A file, and a name with a dot first: `ext::scan` reads folders only.
    let file = dir.join(format!(".download-{}.vsix", std::process::id()));
    let done = fetch(&url, Some(&file)).and_then(|_| crate::vsix::install(&file, dir));
    let _ = std::fs::remove_file(&file);
    let done = done?;
    // What arrived must be what was asked for.
    if !done.id.eq_ignore_ascii_case(&format!("{namespace}.{name}")) {
        let _ = crate::vsix::uninstall(dir, &done.dir);
        return Err(format!(
            "the download was {}, not {namespace}.{name}",
            done.id
        ));
    }
    Ok(done)
}

/// Fetches what an extension's page shows: its metadata, then its README, its changelog
/// and its `package.json`. A file that can't be fetched is left out.
fn details(namespace: &str, name: &str) -> Result<Details, String> {
    let mut d = parse_details(&fetch(&metadata_url(namespace, name)?, None)?)?;
    let text = |url: &Option<String>| -> Option<String> {
        let body = fetch_bytes(url.as_deref()?, None, MAX_TEXT).ok()?;
        Some(String::from_utf8_lossy(&body).into_owned())
    };
    d.readme = text(&d.files[0]);
    d.changelog = text(&d.files[1]);
    let manifest =
        text(&d.files[2]).and_then(|t| serde_json::from_str(t.trim_start_matches('\u{feff}')).ok());
    d.gives = crate::ext::gives(&manifest.unwrap_or_default(), &serde_json::Value::Null);
    Ok(d)
}

/// A picture's frames, each with how long it shows. A still picture has one.
pub type Frames = Vec<(egui::ColorImage, Duration)>;

/// The limits a picture's decoder works under: [`MAX_SIDE`] a side.
fn limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(u64::from(MAX_SIDE) * u64::from(MAX_SIDE) * 4);
    limits
}

/// A decoded image as egui's, made smaller when it is wider or taller than [`SHOWN`].
fn shown(image: image::DynamicImage) -> egui::ColorImage {
    let image = if image.width() > SHOWN.0 || image.height() > SHOWN.1 {
        image.resize(SHOWN.0, SHOWN.1, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let rgba = image.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw())
}

/// An animation's frames, as many as [`MAX_FRAMES`] and [`MAX_ANIMATION_BYTES`] allow.
fn animation<'a>(decoder: impl image::AnimationDecoder<'a>) -> Result<Frames, String> {
    let mut out = Frames::new();
    let mut bytes = 0;
    for frame in decoder.into_frames().take(MAX_FRAMES) {
        let frame = frame.map_err(|e| e.to_string())?;
        let (n, d) = frame.delay().numer_denom_ms();
        let delay = Duration::from_millis(u64::from(n) / u64::from(d.max(1)));
        let delay = if delay < MIN_DELAY {
            Duration::from_millis(100)
        } else {
            delay
        };
        let image = shown(image::DynamicImage::ImageRgba8(frame.into_buffer()));
        bytes += image.pixels.len() * 4;
        if bytes > MAX_ANIMATION_BYTES && !out.is_empty() {
            break;
        }
        out.push((image, delay));
    }
    if out.is_empty() {
        return Err("it has no frame".to_owned());
    }
    Ok(out)
}

/// What an SVG may use: AtomaCode's own fonts for its text, and no file on this machine.
fn svg_options() -> &'static resvg::usvg::Options<'static> {
    static OPTIONS: std::sync::OnceLock<resvg::usvg::Options<'static>> = std::sync::OnceLock::new();
    OPTIONS.get_or_init(|| {
        let mut o = resvg::usvg::Options::default();
        // An `<image href>` to a path would read a file of this machine: none is read.
        o.image_href_resolver.resolve_string = Box::new(|_, _| None);
        let db = o.fontdb_mut();
        for bytes in crate::theme::BUNDLED_FONTS {
            db.load_font_data(bytes.to_vec());
        }
        db.set_sans_serif_family("Geist");
        db.set_serif_family("Geist");
        db.set_monospace_family("Geist Mono");
        o.font_family = "Geist".to_owned();
        o
    })
}

/// Whether `bytes` read as an SVG document.
fn is_svg(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_lowercase();
    let head = head.trim_start_matches('\u{feff}').trim_start();
    (head.starts_with("<svg") || head.starts_with("<?xml") || head.starts_with("<!--"))
        && head.contains("<svg")
}

/// An SVG drawn at its own size, made smaller to fit [`SHOWN`].
fn svg(bytes: &[u8]) -> Result<egui::ColorImage, String> {
    let tree = resvg::usvg::Tree::from_data(bytes, svg_options()).map_err(|e| e.to_string())?;
    let size = tree.size();
    let scale = (SHOWN.0 as f32 / size.width())
        .min(SHOWN.1 as f32 / size.height())
        .min(1.0);
    let w = (size.width() * scale).ceil().max(1.0) as u32;
    let h = (size.height() * scale).ceil().max(1.0) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h).ok_or("it has no size")?;
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let size = [w as usize, h as usize];
    Ok(egui::ColorImage::from_rgba_premultiplied(
        size,
        pixmap.data(),
    ))
}

/// A picture's bytes as frames egui can show: PNG, JPEG, GIF, WebP or SVG, told by the
/// bytes, never by a name. GIF and WebP may move. One wider or taller than [`SHOWN`] is made
/// smaller; one that claims more than [`MAX_SIDE`] a side is refused before its pixels are
/// made.
pub fn decode(bytes: &[u8]) -> Result<Frames, String> {
    use image::ImageDecoder;
    let still = |image: egui::ColorImage| vec![(image, Duration::ZERO)];
    let format = image::guess_format(bytes).ok();
    let cursor = || std::io::Cursor::new(bytes);
    match format {
        Some(image::ImageFormat::Gif) => {
            let mut decoder =
                image::codecs::gif::GifDecoder::new(cursor()).map_err(|e| e.to_string())?;
            decoder.set_limits(limits()).map_err(|e| e.to_string())?;
            animation(decoder)
        }
        Some(image::ImageFormat::WebP) => {
            let mut decoder =
                image::codecs::webp::WebPDecoder::new(cursor()).map_err(|e| e.to_string())?;
            decoder.set_limits(limits()).map_err(|e| e.to_string())?;
            if decoder.has_animation() {
                return animation(decoder);
            }
            let image = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
            Ok(still(shown(image)))
        }
        Some(_) => {
            let mut reader = image::ImageReader::new(cursor())
                .with_guessed_format()
                .map_err(|e| e.to_string())?;
            reader.limits(limits());
            let image = reader.decode().map_err(|e| e.to_string())?;
            Ok(still(shown(image)))
        }
        None if is_svg(bytes) => svg(bytes).map(still),
        None => Err("it is not a picture Atoma Code reads".to_owned()),
    }
}
/// Loads the picture `key` names: `file:` and a path, or an `https` address. Blocks.
fn load_picture(key: &str) -> Result<Frames, String> {
    let bytes = match key.strip_prefix("file:") {
        Some(path) => {
            let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
            if size > MAX_PICTURE {
                return Err("the file is too large".to_owned());
            }
            std::fs::read(path).map_err(|e| e.to_string())?
        }
        None => fetch_bytes(key, None, MAX_PICTURE)?,
    };
    decode(&bytes)
}

/// What the worker is asked.
enum Request {
    Search(String),
    Install {
        namespace: String,
        name: String,
        dir: PathBuf,
    },
    Page {
        namespace: String,
        name: String,
    },
}

/// What the worker answers.
#[derive(Debug, PartialEq)]
pub enum Reply {
    /// The results for this query, and how many the registry has in all.
    Found(String, Results),
    /// `namespace.name` and how its install went.
    Installed(String, Result<Installed, String>),
    /// `namespace.name` and what its page shows.
    Page(String, Result<Box<Details>, String>),
}

/// A picture asked for: on its way, shown, or not to be had.
enum Slot {
    Loading,
    /// Its frames, each with how long it shows, and the whole loop's length.
    Ready(Vec<(egui::TextureHandle, Duration)>, Duration),
    Failed,
}

type Loaded = (String, Result<Frames, String>);

/// The two worker threads and their channels: one for the registry's answers, one for
/// pictures, so a slow picture never holds up a search. Each starts on first use.
pub struct Registry {
    tx: Option<Sender<Request>>,
    rx: Receiver<Reply>,
    replies: Sender<Reply>,
    ctx: egui::Context,
    /// The pictures asked for, by their key, and the bytes of those shown as textures.
    pictures: HashMap<String, Slot>,
    picture_bytes: usize,
    picture_tx: Option<Sender<String>>,
    picture_rx: Receiver<Loaded>,
    loaded: Sender<Loaded>,
    /// Asks for nothing and has no picture: for tests that only draw.
    offline: bool,
}

impl Registry {
    pub fn new(ctx: &egui::Context) -> Self {
        let (replies, rx) = channel();
        let (loaded, picture_rx) = channel();
        Registry {
            tx: None,
            rx,
            replies,
            ctx: ctx.clone(),
            pictures: HashMap::new(),
            picture_bytes: 0,
            picture_tx: None,
            picture_rx,
            loaded,
            offline: false,
        }
    }

    /// A registry that asks for nothing.
    #[cfg(test)]
    pub fn offline(ctx: &egui::Context) -> Self {
        Registry {
            offline: true,
            ..Self::new(ctx)
        }
    }

    fn send(&mut self, request: Request) {
        if self.offline {
            return;
        }
        let tx = self.tx.get_or_insert_with(|| {
            let (tx, requests) = channel::<Request>();
            let (replies, ctx) = (self.replies.clone(), self.ctx.clone());
            std::thread::Builder::new()
                .name("open vsx".into())
                .spawn(move || worker(&requests, &replies, &ctx))
                .ok();
            tx
        });
        let _ = tx.send(request);
    }

    pub fn search(&mut self, query: &str) {
        self.send(Request::Search(query.to_owned()));
    }

    pub fn install(&mut self, found: &Found, dir: &Path) {
        self.send(Request::Install {
            namespace: found.namespace.clone(),
            name: found.name.clone(),
            dir: dir.to_path_buf(),
        });
    }

    /// Asks for what the page of this search result shows; [`Reply::Page`] answers.
    pub fn page(&mut self, found: &Found) {
        self.send(Request::Page {
            namespace: found.namespace.clone(),
            name: found.name.clone(),
        });
    }

    /// The picture `key` names, asked for on first use: `file:` and a path, or an `https`
    /// address. Anything else is not a picture. It is loaded and decoded off the UI thread.
    pub fn picture(&mut self, key: &str) -> Picture {
        match self.pictures.get(key) {
            Some(Slot::Ready(frames, total)) => {
                // A moving picture shows the frame its loop has reached, and asks for a frame
                // when the next is due: only while it is drawn.
                let mut at = Duration::ZERO;
                if !total.is_zero() {
                    let now = self.ctx.input(|i| i.time);
                    at = Duration::from_secs_f64(now % total.as_secs_f64());
                }
                let mut end = Duration::ZERO;
                let shown = frames
                    .iter()
                    .find(|(_, delay)| {
                        end += *delay;
                        at < end
                    })
                    .unwrap_or(&frames[0]);
                if !total.is_zero() {
                    self.ctx.request_repaint_after(end.saturating_sub(at));
                }
                return Picture::Ready(shown.0.id(), shown.0.size_vec2());
            }
            Some(Slot::Loading) => return Picture::Loading,
            Some(Slot::Failed) => return Picture::Failed,
            None => {}
        }
        let web = key.starts_with("https://")
            && key.len() < 2048
            && !key.contains(|c: char| c.is_whitespace() || c.is_control());
        if self.offline || !(web || key.starts_with("file:")) {
            return Picture::Failed;
        }
        if self.pictures.len() >= MAX_PICTURES || self.picture_bytes >= MAX_PICTURE_BYTES {
            // shortcut: all go at once, and those on screen load again; keep the newest
            // ones instead if this is ever seen.
            self.pictures.clear();
            self.picture_bytes = 0;
        }
        let tx = self.picture_tx.get_or_insert_with(|| {
            let (tx, keys) = channel::<String>();
            let (loaded, ctx) = (self.loaded.clone(), self.ctx.clone());
            std::thread::Builder::new()
                .name("pictures".into())
                .spawn(move || {
                    for key in keys {
                        let image = load_picture(&key);
                        if loaded.send((key, image)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                })
                .ok();
            tx
        });
        let _ = tx.send(key.to_owned());
        self.pictures.insert(key.to_owned(), Slot::Loading);
        Picture::Loading
    }

    /// The answers that arrived since the last call. The pictures that arrived become
    /// textures here.
    pub fn poll(&mut self) -> Vec<Reply> {
        for (key, image) in self.picture_rx.try_iter() {
            // One let go since it was asked for is not kept.
            let Some(slot) = self.pictures.get_mut(&key) else {
                continue;
            };
            *slot = match image {
                Ok(frames) => {
                    let options = egui::TextureOptions::LINEAR;
                    let total = if frames.len() > 1 {
                        frames.iter().map(|f| f.1).sum()
                    } else {
                        Duration::ZERO
                    };
                    let textures = frames
                        .into_iter()
                        .enumerate()
                        .map(|(i, (image, delay))| {
                            self.picture_bytes += image.pixels.len() * 4;
                            (
                                self.ctx.load_texture(format!("{key}#{i}"), image, options),
                                delay,
                            )
                        })
                        .collect();
                    Slot::Ready(textures, total)
                }
                Err(_) => Slot::Failed,
            };
        }
        self.rx.try_iter().collect()
    }
}

fn worker(requests: &Receiver<Request>, replies: &Sender<Reply>, ctx: &egui::Context) {
    while let Ok(first) = requests.recv() {
        // Everything waiting: installs and pages all run, and of the searches only the
        // newest.
        let mut waiting: Vec<Request> = std::iter::once(first).chain(requests.try_iter()).collect();
        let newest = waiting
            .iter()
            .rposition(|r| matches!(r, Request::Search(_)));
        let mut i = 0;
        waiting.retain(|r| {
            i += 1;
            !matches!(r, Request::Search(_)) || Some(i - 1) == newest
        });
        for request in waiting {
            let reply = match request {
                Request::Search(query) => {
                    let found =
                        fetch(&search_url(&query), None).and_then(|json| parse_search(&json));
                    Reply::Found(query, found)
                }
                Request::Install {
                    namespace,
                    name,
                    dir,
                } => {
                    let done = install(&namespace, &name, &dir);
                    Reply::Installed(format!("{namespace}.{name}"), done)
                }
                Request::Page { namespace, name } => {
                    let page = details(&namespace, &name).map(Box::new);
                    Reply::Page(format!("{namespace}.{name}"), page)
                }
            };
            if replies.send(reply).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    }
}
#[cfg(test)]
pub mod tests {
    use super::*;

    /// The first two results open-vsx.org sent on 2026-11-14 for `query=rust&size=3`, with
    /// the signature, key and icon addresses cut; then an entry made up for the test, with
    /// only its names.
    pub const SEARCH: &str = r#"{"offset":0,"totalSize":375,"extensions":[
      {"url":"https://open-vsx.org/api/rust-lang/rust-analyzer","files":{"download":"https://open-vsx.org/api/rust-lang/rust-analyzer/0.4.3118/file/rust-lang.rust-analyzer-0.4.3118.vsix"},"name":"rust-analyzer","namespace":"rust-lang","version":"0.4.3118","timestamp":"2026-11-14T00:49:06.517516Z","verified":true,"averageRating":4.521739130434782,"reviewCount":23,"downloadCount":7730687,"displayName":"rust-analyzer","description":"Rust language support for Visual Studio Code","deprecated":false},
      {"url":"https://open-vsx.org/api/vscode/rust","files":{"download":"https://open-vsx.org/api/vscode/rust/1.95.3/file/vscode.rust-1.95.3.vsix"},"name":"rust","namespace":"vscode","version":"1.95.3","timestamp":"2024-12-10T11:10:12.390996Z","verified":true,"downloadCount":324755,"displayName":"Rust Language Basics (built-in)","description":"Provides syntax highlighting and bracket matching in Rust files.","deprecated":false},
      {"name":"bare","namespace":"someone"}]}"#;

    /// The real registry, through the workers: a search, an install of the smallest
    /// extension there is, then a page with its README and its icon. It makes eight requests
    /// to open-vsx.org.
    #[test]
    #[ignore = "contacts open-vsx.org: run by hand"]
    fn searches_and_installs_from_open_vsx() {
        let t = crate::ext::tests::Temp::new("openvsx-real");
        let mut registry = Registry::new(&egui::Context::default());
        let wait = |registry: &mut Registry| {
            let until = Instant::now() + Duration::from_secs(90);
            loop {
                if let Some(reply) = registry.poll().pop() {
                    return reply;
                }
                assert!(Instant::now() < until, "no answer in 90 s");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        let started = Instant::now();
        registry.search("rust language basics");
        let Reply::Found(query, found) = wait(&mut registry) else {
            panic!("a search answers with results");
        };
        let (found, total) = found.unwrap();
        println!(
            "  `{query}`: {} of {total} in {:?}",
            found.len(),
            started.elapsed()
        );
        let rust = found
            .iter()
            .find(|f| f.id() == "vscode.rust")
            .expect("vscode.rust is among the results");
        registry.install(rust, &t.0);
        let Reply::Installed(id, done) = wait(&mut registry) else {
            panic!("an install answers with its outcome");
        };
        let done = done.unwrap();
        println!(
            "  installed {id} {} in {:?}",
            done.version,
            started.elapsed()
        );
        assert_eq!(done.id, "vscode.rust");
        let (installed, problems) = crate::ext::scan(&t.0);
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(installed[0].languages[0].id, "rust");
        assert!(
            !t.0.join(format!(".download-{}.vsix", std::process::id()))
                .exists()
        );

        // A page: the details, the README, what the manifest gives, and the icon.
        let started = Instant::now();
        registry.search("rust-analyzer");
        let Reply::Found(_, found) = wait(&mut registry) else {
            panic!("a search answers with results");
        };
        let (found, _) = found.unwrap();
        let ra = found
            .iter()
            .find(|f| f.id() == "rust-lang.rust-analyzer")
            .expect("rust-analyzer is among the results");
        let icon = ra.icon.clone().expect("a search result names its icon");
        registry.page(ra);
        let Reply::Page(id, page) = wait(&mut registry) else {
            panic!("a page answers with its details");
        };
        let page = page.unwrap();
        println!(
            "  page of {id} {}: README {} bytes, changelog {:?}, {} sections, in {:?}",
            page.found.version,
            page.readme.as_ref().map_or(0, String::len),
            page.changelog.as_ref().map(String::len),
            page.gives.len(),
            started.elapsed()
        );
        assert!(page.readme.is_some_and(|r| r.contains("rust-analyzer")));
        assert!(
            page.gives
                .iter()
                .any(|g| !g.used && g.lines.iter().any(|l| l.ends_with("commands")))
        );
        let until = Instant::now() + Duration::from_secs(60);
        let size = loop {
            let _ = registry.poll();
            match registry.picture(&icon) {
                Picture::Ready(_, size) => break size,
                Picture::Failed => panic!("the icon didn't load"),
                Picture::Loading => assert!(Instant::now() < until, "no icon in 60 s"),
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        println!("  icon {size:?} in {:?}", started.elapsed());
    }

    #[test]
    fn reads_a_search_answer() {
        let (found, total) = parse_search(SEARCH).unwrap();
        assert_eq!(total, 375);
        assert_eq!(found.len(), 3);
        let ra = &found[0];
        assert_eq!(
            (ra.id().as_str(), ra.version.as_str()),
            ("rust-lang.rust-analyzer", "0.4.3118")
        );
        assert_eq!(
            (ra.title.as_str(), ra.downloads, ra.verified),
            ("rust-analyzer", 7_730_687, true)
        );
        assert_eq!(found[1].title, "Rust Language Basics (built-in)");
        // An entry with only its names still reads: the title falls back to the name.
        assert_eq!(
            (
                found[2].title.as_str(),
                found[2].verified,
                found[2].downloads
            ),
            ("bare", false, 0)
        );
        assert!(
            parse_search("<html>busy</html>")
                .unwrap_err()
                .contains("can't read")
        );
        assert_eq!(parse_search("{}").unwrap(), (vec![], 0));
    }

    #[test]
    fn picks_the_universal_build_then_this_platform() {
        let both = format!(
            r#"{{"downloads":{{"{}":"https://open-vsx.org/p.vsix","universal":"https://open-vsx.org/u.vsix"}},"files":{{"download":"https://open-vsx.org/d.vsix"}}}}"#,
            platform()
        );
        assert_eq!(download_url(&both).unwrap(), "https://open-vsx.org/u.vsix");
        let ours = format!(
            r#"{{"downloads":{{"{}":"https://open-vsx.org/p.vsix","other-os":"https://open-vsx.org/o.vsix"}},"files":{{"download":"https://open-vsx.org/d.vsix"}}}}"#,
            platform()
        );
        assert_eq!(download_url(&ours).unwrap(), "https://open-vsx.org/p.vsix");
        let default = r#"{"files":{"download":"https://open-vsx.org/d.vsix"}}"#;
        assert_eq!(
            download_url(default).unwrap(),
            "https://open-vsx.org/d.vsix"
        );
        // Never an option, a file or plain HTTP as a curl argument.
        for bad in [
            "--output=/x",
            "file:///etc/passwd",
            "http://open-vsx.org/x",
            "https://a b",
        ] {
            let json = format!(r#"{{"files":{{"download":"{bad}"}}}}"#);
            assert!(
                download_url(&json).unwrap_err().contains("won't use"),
                "{bad}"
            );
        }
        assert!(download_url("{}").unwrap_err().contains("no download"));
    }

    #[test]
    fn addresses_are_encoded_and_checked() {
        assert_eq!(
            search_url("c++ & \"x\"/é"),
            "https://open-vsx.org/api/-/search?query=c%2B%2B%20%26%20%22x%22%2F%C3%A9&size=30&sortBy=relevance"
        );
        assert_eq!(
            metadata_url("rust-lang", "rust-analyzer").unwrap(),
            "https://open-vsx.org/api/rust-lang/rust-analyzer"
        );
        for (ns, name) in [("a/b", "c"), ("a", "../x"), ("", "x"), ("a", "x?y=1")] {
            assert!(metadata_url(ns, name).is_err(), "{ns} {name}");
        }
    }

    /// What open-vsx.org sent on 2026-11-15 for `GET /api/rust-lang/rust-analyzer`, with
    /// the fields AtomaCode doesn't read cut, and a changelog address added for the test.
    pub const DETAILS: &str = r#"{"namespaceUrl":"https://open-vsx.org/api/rust-lang","reviewsUrl":"https://open-vsx.org/api/rust-lang/rust-analyzer/reviews",
      "files":{"download":"https://open-vsx.org/api/rust-lang/rust-analyzer/0.4.3119/file/rust-lang.rust-analyzer-0.4.3119.vsix",
               "manifest":"https://open-vsx.org/api/rust-lang/rust-analyzer/0.4.3119/file/package.json",
               "icon":"https://open-vsx.org/api/rust-lang/rust-analyzer/0.4.3119/file/icon.png",
               "readme":"https://open-vsx.org/api/rust-lang/rust-analyzer/0.4.3119/file/README.md",
               "changelog":"http://open-vsx.org/api/rust-lang/rust-analyzer/0.4.3119/file/CHANGELOG.md",
               "license":"https://open-vsx.org/api/rust-lang/rust-analyzer/0.4.3119/file/LICENSE.txt"},
      "name":"rust-analyzer","namespace":"rust-lang","version":"0.4.3119","preRelease":true,
      "publishedBy":{"loginName":"rust-lang-owner"},"verified":true,"namespaceDisplayName":"rust-lang",
      "timestamp":"2026-11-15T00:49:37.498056Z","displayName":"rust-analyzer",
      "description":"Rust language support for Visual Studio Code","engines":{"vscode":"^1.93.0"},
      "categories":["Formatters","Programming Languages"],"license":"MIT OR Apache-2.0",
      "homepage":"https://rust-analyzer.github.io/","repository":"https://github.com/rust-lang/rust-analyzer.git",
      "bugs":"https://github.com/rust-lang/rust-analyzer/issues","averageRating":4.521739130434782,
      "downloadCount":7736031,"reviewCount":23,"deprecated":false,"downloadable":true}"#;

    #[test]
    fn reads_an_extensions_details() {
        let d = parse_details(DETAILS).unwrap();
        assert_eq!(d.found.id(), "rust-lang.rust-analyzer");
        assert_eq!(
            (
                d.found.version.as_str(),
                d.found.downloads,
                d.found.verified
            ),
            ("0.4.3119", 7_736_031, true)
        );
        assert_eq!(d.licence, "MIT OR Apache-2.0");
        assert_eq!(d.updated, "2026-11-15");
        assert_eq!(
            d.rating.map(|r| (format!("{:.1}", r.0), r.1)),
            Some(("4.5".into(), 23))
        );
        let icon = "https://open-vsx.org/api/rust-lang/rust-analyzer/0.4.3119/file/icon.png";
        assert_eq!(d.icon.as_deref(), Some(icon));
        assert_eq!(d.found.icon.as_deref(), Some(icon));
        assert_eq!(
            d.links,
            [
                (
                    "Repository",
                    "https://github.com/rust-lang/rust-analyzer".to_owned()
                ),
                ("Home page", "https://rust-analyzer.github.io/".to_owned()),
                (
                    "Issues",
                    "https://github.com/rust-lang/rust-analyzer/issues".to_owned()
                ),
            ]
        );
        // The files to fetch: an address that is not https is not one.
        assert!(
            d.files[0]
                .as_deref()
                .is_some_and(|u| u.ends_with("/README.md"))
        );
        assert_eq!(d.files[1], None, "the changelog's address is plain http");
        assert!(
            d.files[2]
                .as_deref()
                .is_some_and(|u| u.ends_with("/package.json"))
        );
        assert!(
            d.readme.is_none() && d.gives.is_empty(),
            "nothing is fetched yet"
        );
        // No ratings yet is no rating; an answer that is not JSON is said.
        let unrated = DETAILS.replace("\"reviewCount\":23", "\"reviewCount\":0");
        assert_eq!(parse_details(&unrated).unwrap().rating, None);
        assert!(parse_details("<html>").unwrap_err().contains("can't read"));
        assert!(parse_details("{}").is_err(), "an extension has a name");
    }

    /// A picture file as bytes.
    fn encoded(width: u32, height: u32, format: image::ImageFormat) -> Vec<u8> {
        let pixels = image::RgbImage::from_fn(width, height, |x, _| image::Rgb([x as u8, 40, 200]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        pixels.write_to(&mut bytes, format).unwrap();
        bytes.into_inner()
    }

    /// An animation of `n` frames, `delay_ms` apart, in `format` (GIF or WebP).
    fn animated(n: u8, delay_ms: u32, format: image::ImageFormat) -> Vec<u8> {
        use image::codecs::gif::{GifEncoder, Repeat};
        let frames = (0..n).map(|i| {
            let pixels = image::RgbaImage::from_pixel(6, 4, image::Rgba([i * 40, 0, 0, 255]));
            image::Frame::from_parts(pixels, 0, 0, image::Delay::from_numer_denom_ms(delay_ms, 1))
        });
        let mut bytes = Vec::new();
        assert_eq!(
            format,
            image::ImageFormat::Gif,
            "image writes animated GIF only"
        );
        let mut encoder = GifEncoder::new(&mut bytes);
        encoder.set_repeat(Repeat::Infinite).unwrap();
        encoder.encode_frames(frames).unwrap();
        drop(encoder);
        bytes
    }

    #[test]
    fn decodes_each_format_and_nothing_else() {
        let png = decode(&encoded(4, 2, image::ImageFormat::Png)).unwrap();
        assert_eq!((png.len(), png[0].0.size), (1, [4, 2]));
        assert_eq!(png[0].0.pixels[1], egui::Color32::from_rgb(1, 40, 200));
        assert_eq!(png[0].1, Duration::ZERO, "a still picture has no delay");
        for format in [
            image::ImageFormat::Jpeg,
            image::ImageFormat::WebP,
            image::ImageFormat::Gif,
        ] {
            let still = decode(&encoded(16, 8, format)).unwrap();
            assert_eq!((still.len(), still[0].0.size), (1, [16, 8]), "{format:?}");
        }
        // A moving GIF: every frame, with its delay; a delay of 0 is read as 100 ms.
        let moving = decode(&animated(3, 50, image::ImageFormat::Gif)).unwrap();
        let delays: Vec<u128> = moving.iter().map(|f| f.1.as_millis()).collect();
        assert_eq!(delays, [50, 50, 50]);
        assert_eq!(moving[2].0.pixels[0], egui::Color32::from_rgb(80, 0, 0));
        let fast = decode(&animated(2, 0, image::ImageFormat::Gif)).unwrap();
        assert!(fast.iter().all(|f| f.1 == Duration::from_millis(100)));
        // An SVG, with its text set in AtomaCode's own font; one too large is made smaller.
        let svg = br#"<?xml version="1.0"?>
            <svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
              <rect width="40" height="20" fill="blue"/>
              <text x="2" y="16" font-size="16" fill="white">Ab</text></svg>"#;
        let drawn = decode(svg).unwrap();
        assert_eq!(drawn[0].0.size, [40, 20]);
        let ink = drawn[0].0.pixels.iter().filter(|p| p.r() > 200).count();
        assert!(ink > 10, "the text is drawn: {ink} light pixels");
        let big = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4800" height="100"/>"#;
        assert_eq!(decode(big).unwrap()[0].0.size, [1200, 25]);
        // An SVG's `<image>` may not read a file of this machine.
        let t = crate::ext::tests::Temp::new("svg-href");
        let local = t.0.join("secret.png");
        std::fs::write(&local, encoded(4, 4, image::ImageFormat::Png)).unwrap();
        let reads = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="4" height="4"><image width="4" height="4" xlink:href="{}"/></svg>"#,
            local.display()
        );
        let shown = decode(reads.as_bytes()).unwrap();
        assert!(
            shown[0].0.pixels.iter().all(|p| p.a() == 0),
            "nothing was read"
        );
        // One too large for a page is made smaller, with its proportions.
        let wide = decode(&encoded(2400, 20, image::ImageFormat::Png)).unwrap();
        assert_eq!(wide[0].0.size, [1200, 10]);
        // A web page, a cut-off file, a broken GIF and nothing are not pictures.
        let png_bytes = encoded(4, 2, image::ImageFormat::Png);
        for bad in [
            &b"GIF89a\x01\x00\x01\x00\x80\x00\x00"[..],
            b"<html>not found</html>",
            b"<svg><unclosed",
            &png_bytes[..20],
            b"",
        ] {
            assert!(decode(bad).is_err(), "{:?}", String::from_utf8_lossy(bad));
        }
        // A picture that claims a huge size is refused before its pixels are made.
        let mut huge = encoded(4, 2, image::ImageFormat::Png);
        huge[16..24].copy_from_slice(&[0, 0, 0x4e, 0x20, 0, 0, 0x4e, 0x20]);
        assert!(decode(&huge).is_err(), "20000 by 20000");
    }

    /// A moving picture shows the frame its loop has reached.
    #[test]
    fn a_moving_picture_shows_its_frames_in_turn() {
        let t = crate::ext::tests::Temp::new("moving");
        let file = t.0.join("demo.gif");
        std::fs::write(&file, animated(3, 100, image::ImageFormat::Gif)).unwrap();
        let ctx = egui::Context::default();
        let mut registry = Registry::new(&ctx);
        let key = format!("file:{}", file.display());
        let until = Instant::now() + Duration::from_secs(20);
        while !matches!(registry.picture(&key), Picture::Ready(..)) {
            let _ = registry.poll();
            assert!(Instant::now() < until, "the picture didn't load");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(registry.picture_bytes, 3 * 6 * 4 * 4, "three frames");
        let mut shown = Vec::new();
        for at in [0.05, 0.15, 0.25, 0.35] {
            let input = egui::RawInput {
                time: Some(at),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |_| {
                if let Picture::Ready(id, _) = registry.picture(&key) {
                    shown.push(id);
                }
            });
            out.textures_delta.clear();
        }
        assert_eq!(shown.len(), 4);
        assert!(shown[0] != shown[1] && shown[1] != shown[2], "{shown:?}");
        assert_eq!(shown[3], shown[0], "the loop starts again after 300 ms");
    }
    /// A picture is loaded off the UI thread and becomes a texture; a key that is no
    /// picture, a missing file and an offline registry give none, and ask for nothing.
    #[test]
    fn a_picture_loads_from_a_file_once() {
        let t = crate::ext::tests::Temp::new("pictures");
        let file = t.0.join("icon.png");
        std::fs::write(&file, encoded(8, 6, image::ImageFormat::Png)).unwrap();
        let ctx = egui::Context::default();
        let mut registry = Registry::new(&ctx);
        let wait = |registry: &mut Registry, key: &str| {
            let until = Instant::now() + Duration::from_secs(20);
            loop {
                let _ = registry.poll();
                match registry.picture(key) {
                    Picture::Loading => {}
                    done => return done,
                }
                assert!(Instant::now() < until, "the picture didn't load");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let key = format!("file:{}", file.display());
        assert!(matches!(registry.picture(&key), Picture::Loading));
        let Picture::Ready(_, size) = wait(&mut registry, &key) else {
            panic!("the file is a picture");
        };
        assert_eq!(size, egui::vec2(8.0, 6.0));
        assert_eq!(registry.picture_bytes, 8 * 6 * 4);
        let missing = format!("file:{}", t.0.join("none.png").display());
        assert!(matches!(wait(&mut registry, &missing), Picture::Failed));
        for not_one in [
            "http://plain.example/a.png",
            "ftp://x/a.png",
            "a.png",
            "https://a b/c.png",
        ] {
            assert!(
                matches!(registry.picture(not_one), Picture::Failed),
                "{not_one}"
            );
        }
        assert_eq!(
            registry.pictures.len(),
            2,
            "only the two files were asked for"
        );
        let mut offline = Registry::offline(&ctx);
        assert!(matches!(offline.picture(&key), Picture::Failed));
        assert!(offline.picture_tx.is_none() && offline.tx.is_none());
    }
}
