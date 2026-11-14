//! The Open VSX registry (ADR 0020 decision 5): searching it, and installing from it.
//!
//! Requests go through the system's `curl` (as ADR 0012 decision 9 does), on one worker
//! thread, at least 400 ms apart: Open VSX allows under 3 requests a second. Nothing is
//! asked until the Extensions view searches or installs. The Microsoft Marketplace is never
//! contacted.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::vsix::Installed;

const API: &str = "https://open-vsx.org/api";
/// The least time between two requests.
const GAP: Duration = Duration::from_millis(400);
/// Search results asked for at once.
const PAGE: usize = 30;
/// Most bytes of a JSON answer, and of one download.
const MAX_JSON: u64 = 8 << 20;
const MAX_DOWNLOAD: &str = "536870912";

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
        .map_err(|e| format!("Open VSX sent an answer AtomaCode can't read: {e}"))?;
    let found = raw
        .extensions
        .into_iter()
        .map(|r| Found {
            title: if r.display_name.is_empty() {
                r.name.clone()
            } else {
                r.display_name
            },
            namespace: r.namespace,
            name: r.name,
            version: r.version,
            description: r.description,
            downloads: r.download_count,
            verified: r.verified,
            deprecated: r.deprecated,
        })
        .collect();
    Ok((found, raw.total_size))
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
        .map_err(|e| format!("Open VSX sent an answer AtomaCode can't read: {e}"))?;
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
        return Err("Open VSX gave a download address AtomaCode won't use".to_owned());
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

/// Fetches `url` with curl: into `to`, or as text when `to` is `None`. Blocks.
fn fetch(url: &str, to: Option<&Path>) -> Result<String, String> {
    let mut cmd = crate::proc::command("curl")
        .map_err(|_| "curl was not found on PATH, so Open VSX can't be reached.".to_owned())?;
    // HTTPS only, redirects too (downloads move to openvsx.eclipsecontent.org). A stalled
    // connection fails after 30 s under 1 KB/s.
    cmd.args(["-fsSL", "--proto", "=https", "--proto-redir", "=https"])
        .args(["--retry", "1", "--connect-timeout", "20"])
        .args(["--speed-limit", "1024", "--speed-time", "30"])
        .args(["--max-filesize", MAX_DOWNLOAD]);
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
        let _ = out.take(MAX_JSON).read_to_end(&mut body);
    }
    let mut err = String::new();
    if let Some(mut s) = p.child().stderr.take() {
        let _ = s.read_to_string(&mut err);
    }
    if p.child().wait().is_ok_and(|s| s.success()) {
        Ok(String::from_utf8_lossy(&body).into_owned())
    } else {
        let line = err.trim().lines().next().unwrap_or("curl failed");
        Err(format!("Open VSX couldn't be reached: {line}"))
    }
}

/// Downloads the newest build of `namespace.name` and installs it into `dir`.
fn install(namespace: &str, name: &str, dir: &Path) -> Result<Installed, String> {
    let metadata = fetch(&metadata_url(namespace, name)?, None)?;
    let url = download_url(&metadata)?;
    std::thread::sleep(GAP);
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

/// What the worker is asked.
enum Request {
    Search(String),
    Install {
        namespace: String,
        name: String,
        dir: PathBuf,
    },
}

/// What the worker answers.
#[derive(Debug, PartialEq)]
pub enum Reply {
    /// The results for this query, and how many the registry has in all.
    Found(String, Results),
    /// `namespace.name` and how its install went.
    Installed(String, Result<Installed, String>),
}

/// The worker thread and its two channels. It starts on first use.
pub struct Registry {
    tx: Option<Sender<Request>>,
    rx: Receiver<Reply>,
    replies: Sender<Reply>,
    ctx: egui::Context,
}

impl Registry {
    pub fn new(ctx: &egui::Context) -> Self {
        let (replies, rx) = channel();
        Registry {
            tx: None,
            rx,
            replies,
            ctx: ctx.clone(),
        }
    }

    fn send(&mut self, request: Request) {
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

    /// The answers that arrived since the last call.
    pub fn poll(&self) -> Vec<Reply> {
        self.rx.try_iter().collect()
    }
}

fn worker(requests: &Receiver<Request>, replies: &Sender<Reply>, ctx: &egui::Context) {
    let mut last: Option<Instant> = None;
    while let Ok(first) = requests.recv() {
        // Everything waiting: installs all run, and of the searches only the newest.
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
            if let Some(wait) = last.and_then(|t| GAP.checked_sub(t.elapsed())) {
                std::thread::sleep(wait);
            }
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
            };
            last = Some(Instant::now());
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

    /// The real registry, through the worker: a search, then an install of the smallest
    /// extension there is. It makes three requests to open-vsx.org.
    #[test]
    #[ignore = "contacts open-vsx.org: run by hand"]
    fn searches_and_installs_from_open_vsx() {
        let t = crate::ext::tests::Temp::new("openvsx-real");
        let mut registry = Registry::new(&egui::Context::default());
        let wait = |registry: &Registry| {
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
        let Reply::Found(query, found) = wait(&registry) else {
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
        let Reply::Installed(id, done) = wait(&registry) else {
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
}
