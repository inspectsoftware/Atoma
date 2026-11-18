//! Discord Rich Presence (ADR 0024): what is open here, on the user's Discord profile. Off
//! unless `[discord] presence = true`. Discord's desktop app listens on a local pipe; one
//! worker thread talks to it, so the window never waits for Discord.

use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::settings::Discord;

/// The "Atoma Code" application in Discord's developer portal. Public, not a secret: Discord
/// shows that application's name and finds the pictures below among its art assets.
const CLIENT_ID: &str = "1572659930601623705";
const NAME: &str = "Atoma Code";
/// The art asset of the Atoma Code logo. A language's asset is named in [`language`].
const LOGO: &str = "atoma-code";

/// Discord's frame opcodes (its RPC documentation, "IPC").
const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const PING: u32 = 3;
const PONG: u32 = 4;
/// No answer of Discord's comes near this; a longer one is not Discord.
const MAX_FRAME: usize = 64 * 1024;

/// The least time between two updates, and between two tries to reach Discord. Discord's
/// documentation names no limit today; 15 s is the one its older RPC pages gave.
const EVERY: Duration = Duration::from_secs(15);
/// With no change of the folder, the file or the caret for this long, the card says so
/// (owner, 2026-11-18).
const IDLE: Duration = Duration::from_secs(10 * 60);

/// What is open, as the window knows it. [`activity`] leaves out what `show` hides.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub show: Discord,
    pub folder: Option<String>,
    /// The open file's name, and its language's art asset and name ([`language`]).
    pub file: Option<(String, Option<(&'static str, &'static str)>)>,
    /// 1-based line and column.
    pub caret: Option<(usize, usize)>,
    /// The repository's web address ([`repo_url`]).
    pub repository: Option<String>,
}

/// A file's language as Discord shows it: the art asset's key and the name. The same
/// endings as the file's icon.
pub fn language(path: &Path) -> Option<(&'static str, &'static str)> {
    use crate::icons::Icon;
    Some(match Icon::for_path(path) {
        Icon::Luau => ("luau", "Luau"),
        Icon::Rust => ("rust", "Rust"),
        Icon::Python => ("python", "Python"),
        Icon::JavaScript => ("javascript", "JavaScript"),
        Icon::TypeScript => ("typescript", "TypeScript"),
        Icon::Go => ("go", "Go"),
        Icon::C => ("c", "C"),
        Icon::Cpp => ("cpp", "C++"),
        Icon::CSharp => ("csharp", "C#"),
        Icon::Java => ("java", "Java"),
        Icon::Html => ("html", "HTML"),
        Icon::Css => ("css", "CSS"),
        Icon::Json => ("json", "JSON"),
        Icon::Yaml => ("yaml", "YAML"),
        Icon::Toml => ("toml", "TOML"),
        Icon::Markdown => ("markdown", "Markdown"),
        Icon::Shell => ("shell", "Shell"),
        _ => return None,
    })
}

/// A git remote as a link anyone may be shown: `https://host/path`, with no user name,
/// password or token. `None` for a folder on disk and anything else that is no such address.
pub fn repo_url(remote: &str) -> Option<String> {
    let r = remote.trim();
    let (authority, path, ssh) = if let Some(rest) = r.strip_prefix("https://") {
        let (a, p) = rest.split_once('/')?;
        (a, p, false)
    } else if let Some(rest) = r.strip_prefix("ssh://") {
        let (a, p) = rest.split_once('/')?;
        (a, p, true)
    } else {
        // `git@host:owner/repo`. Without the `@` it could be `C:/a/folder`.
        let (a, p) = r.split_once(':')?;
        if !a.contains('@') || a.contains('/') {
            return None;
        }
        (a, p, true)
    };
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    // An ssh port is not the web server's.
    let host = if ssh {
        host.split(':').next().unwrap_or(host)
    } else {
        host
    };
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let plain =
        |s: &str| !s.is_empty() && !s.contains(|c: char| c.is_whitespace() || c.is_control());
    if !plain(host) || !plain(path) {
        return None;
    }
    let url = format!("https://{host}/{path}");
    // Discord's limit for a button's address.
    (url.len() <= 512).then_some(url)
}

/// At most the 128 characters Discord takes for a line of the card.
fn clip(s: &str) -> String {
    s.chars().take(128).collect()
}

/// The card as Discord's activity object. `idle`: nothing changed for a while.
fn activity(c: &Card, idle: bool) -> Value {
    let show = &c.show;
    let file = c.file.as_ref().filter(|_| !idle);
    let language = file.and_then(|(_, l)| *l).filter(|_| show.language);
    let state = match file {
        None => "Idling...".to_owned(),
        Some((name, _)) if show.file => match c.caret.filter(|_| show.position) {
            Some((line, col)) => format!("Working on {name}:{line}:{col}"),
            None => format!("Working on {name}"),
        },
        Some(_) => match language {
            Some((_, name)) => format!("Working in {name}"),
            None => "Working on a file".to_owned(),
        },
    };
    // The Atoma Code logo is the big picture; the language's is the badge on it (owner,
    // 2026-11-18).
    let mut assets = json!({"large_image": LOGO, "large_text": NAME});
    if let Some((key, name)) = language {
        // Discord refuses a hover text of one character.
        let text = if name.len() < 2 {
            format!("{name} language")
        } else {
            name.to_owned()
        };
        assets["small_image"] = key.into();
        assets["small_text"] = text.into();
    }
    let mut a = json!({"state": clip(&state), "assets": assets});
    if let Some(f) = c.folder.as_ref().filter(|_| show.folder) {
        a["details"] = clip(&format!("In {f}")).into();
    }
    if let Some(url) = c.repository.as_ref().filter(|_| show.repository) {
        a["buttons"] = json!([{"label": "View Repository", "url": url}]);
    }
    a
}

/// One frame: the opcode and the body's length, each 4 bytes little-endian, then the JSON.
fn write_frame(w: &mut impl Write, op: u32, body: &Value) -> io::Result<()> {
    let body = body.to_string();
    let mut buf = Vec::with_capacity(8 + body.len());
    buf.extend(op.to_le_bytes());
    buf.extend((body.len() as u32).to_le_bytes());
    buf.extend(body.as_bytes());
    // In one write: on Windows the pipe carries messages.
    w.write_all(&buf)?;
    w.flush()
}

fn read_frame(r: &mut impl Read) -> io::Result<(u32, Value)> {
    let mut head = [0u8; 8];
    r.read_exact(&mut head)?;
    let [a, b, c, d, e, f, g, h] = head;
    let len = u32::from_le_bytes([e, f, g, h]) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("a frame of {len} bytes"),
        ));
    }
    let mut body = vec![0; len];
    r.read_exact(&mut body)?;
    let body =
        serde_json::from_slice(&body).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok((u32::from_le_bytes([a, b, c, d]), body))
}

/// Discord's end of the pipe.
trait Pipe: Read + Write + Send {}
impl<T: Read + Write + Send> Pipe for T {}

/// The handshake. A refusal, of an unknown client id say, comes as a close with a message.
fn hello(p: &mut (impl Read + Write)) -> io::Result<()> {
    write_frame(p, HANDSHAKE, &json!({"v": 1, "client_id": CLIENT_ID}))?;
    let (op, body) = read_frame(p)?;
    if op != FRAME {
        let why = body["message"].as_str().unwrap_or("it closed the pipe");
        return Err(io::Error::other(why.to_owned()));
    }
    Ok(())
}

/// Sets the activity, or clears it with `None`, and returns Discord's answer.
// shortcut: a Discord that never answers holds the worker for good (a pipe's read has no
// time limit in std), upgrade to overlapped I/O if that is ever seen.
fn set_activity(
    p: &mut (impl Read + Write),
    activity: Option<&Value>,
    nonce: u64,
) -> io::Result<Value> {
    let mut body = json!({
        "cmd": "SET_ACTIVITY",
        "args": {"pid": std::process::id()},
        "nonce": nonce.to_string(),
    });
    // To clear, the activity is left out.
    if let Some(a) = activity {
        body["args"]["activity"] = a.clone();
    }
    write_frame(p, FRAME, &body)?;
    loop {
        let (op, body) = read_frame(p)?;
        match op {
            PING => write_frame(p, PONG, &body)?,
            FRAME if body["evt"] == "ERROR" => {
                let why = body["data"]["message"]
                    .as_str()
                    .unwrap_or("no reason given");
                return Err(io::Error::other(why.to_owned()));
            }
            FRAME => return Ok(body),
            _ => return Err(io::ErrorKind::ConnectionAborted.into()),
        }
    }
}

#[cfg(windows)]
fn open(n: u8) -> io::Result<Box<dyn Pipe>> {
    let pipe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(format!(r"\\?\pipe\discord-ipc-{n}"))?;
    Ok(Box::new(pipe))
}

#[cfg(unix)]
fn open(n: u8) -> io::Result<Box<dyn Pipe>> {
    let dir = ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .iter()
        .find_map(std::env::var_os)
        .unwrap_or_else(|| "/tmp".into());
    let path = Path::new(&dir).join(format!("discord-ipc-{n}"));
    Ok(Box::new(std::os::unix::net::UnixStream::connect(path)?))
}

/// The first of Discord's ten pipes that answers the handshake.
fn connect() -> io::Result<Box<dyn Pipe>> {
    connect_with(open)
}

/// [`connect`] with another way to open pipe `n` (tests). Discord's refusal on one pipe is
/// the error, not the pipes after it that don't exist.
fn connect_with(
    mut open: impl FnMut(u8) -> io::Result<Box<dyn Pipe>>,
) -> io::Result<Box<dyn Pipe>> {
    let mut why = io::Error::from(io::ErrorKind::NotFound);
    for n in 0..10 {
        match open(n).and_then(|mut p| hello(&mut p).map(|()| p)) {
            Ok(p) => return Ok(p),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// The worker: shows the newest card it was sent, `None` for no card, until the sender is
/// dropped. `notes` gets what the user should read in Output.
fn work(
    cards: Receiver<Option<Card>>,
    notes: Sender<String>,
    started: u64,
    mut connect: impl FnMut() -> io::Result<Box<dyn Pipe>>,
) {
    let mut pipe: Option<Box<dyn Pipe>> = None;
    let mut want: Option<Card> = None;
    let mut changed = Instant::now();
    // What Discord shows, as far as this thread knows.
    // shortcut: a Discord restarted while nothing changes here shows no card until the next
    // change, upgrade to a ping on a timer if that is missed.
    let mut shown: Option<Value> = None;
    let mut tried: Option<Instant> = None;
    let mut nonce = 0u64;
    let mut said = String::new();
    loop {
        let idle = changed.elapsed() >= IDLE;
        let target = want.as_ref().map(|c| {
            let mut a = activity(c, idle);
            if c.show.elapsed {
                a["timestamps"] = json!({"start": started});
            }
            a
        });
        let wait = if target == shown {
            match &want {
                Some(_) if !idle => IDLE.saturating_sub(changed.elapsed()),
                _ => Duration::from_secs(3600),
            }
        } else if target.is_none() {
            // Off: at once, whatever was sent a moment ago. Closing the pipe clears the card
            // too, should Discord not take the command.
            if let Some(mut p) = pipe.take() {
                nonce += 1;
                let _ = set_activity(&mut p, None, nonce);
            }
            shown = None;
            continue;
        } else if let Some(left) = tried.and_then(|t| EVERY.checked_sub(t.elapsed())) {
            left
        } else {
            tried = Some(Instant::now());
            nonce += 1;
            let sent = (|| {
                if pipe.is_none() {
                    pipe = Some(connect()?);
                    said.clear();
                    let _ = notes.send("Discord: connected.".to_owned());
                }
                let p = pipe.as_mut().expect("just connected");
                set_activity(p, target.as_ref(), nonce).map(drop)
            })();
            match sent {
                Ok(()) => shown = target,
                Err(e) => {
                    pipe = None;
                    shown = None;
                    // Not found: Discord isn't running, which is no news.
                    let why = format!("Discord: the card isn't shown ({e}).");
                    if e.kind() != io::ErrorKind::NotFound && why != said {
                        let _ = notes.send(why.clone());
                        said = why;
                    }
                }
            }
            continue;
        };
        match cards.recv_timeout(wait) {
            Ok(card) => {
                if card != want {
                    want = card;
                    changed = Instant::now();
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// The window's side: hands the worker each card that differs from the one before.
pub struct Presence {
    /// When the app started, in Unix milliseconds: the card's timer counts from it.
    started: u64,
    last: Option<Card>,
    /// The worker, once a card was ever shown.
    worker: Option<(Sender<Option<Card>>, Receiver<String>)>,
}

impl Default for Presence {
    fn default() -> Self {
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        Presence {
            started,
            last: None,
            worker: None,
        }
    }
}

impl Presence {
    /// What Discord should show now; `None` for no card.
    pub fn set(&mut self, card: Option<Card>) {
        if card == self.last {
            return;
        }
        let started = self.started;
        let (cards, _) = self.worker.get_or_insert_with(|| {
            let (cards, rx) = channel();
            let (notes, lines) = channel();
            std::thread::spawn(move || work(rx, notes, started, connect));
            (cards, lines)
        });
        let _ = cards.send(card.clone());
        self.last = card;
    }

    /// A line for Output, if the worker has one.
    pub fn note(&mut self) -> Option<String> {
        self.worker.as_ref()?.1.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn card() -> Card {
        Card {
            show: Discord {
                presence: true,
                ..Discord::default()
            },
            folder: Some("Atoma".into()),
            file: Some(("main.rs".into(), Some(("rust", "Rust")))),
            caret: Some((8, 12)),
            repository: Some("https://github.com/o/r".into()),
        }
    }

    #[test]
    fn a_frame_reads_back_and_a_huge_one_is_refused() {
        let mut buf = Vec::new();
        write_frame(&mut buf, FRAME, &json!({"cmd": "X"})).unwrap();
        assert_eq!(&buf[..8], &[1, 0, 0, 0, 11, 0, 0, 0]);
        let (op, body) = read_frame(&mut buf.as_slice()).unwrap();
        assert_eq!((op, body), (FRAME, json!({"cmd": "X"})));

        let mut huge = vec![1, 0, 0, 0];
        huge.extend(u32::MAX.to_le_bytes());
        let e = read_frame(&mut huge.as_slice()).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_remote_becomes_a_link_without_its_secrets() {
        let cases = [
            ("https://github.com/o/r.git", Some("https://github.com/o/r")),
            ("https://github.com/o/r/\n", Some("https://github.com/o/r")),
            // A token never leaves this computer.
            (
                "https://me:ghp_secret@github.com/o/r.git",
                Some("https://github.com/o/r"),
            ),
            (
                "https://host/o/r.git?token=secret",
                Some("https://host/o/r"),
            ),
            ("git@github.com:o/r.git", Some("https://github.com/o/r")),
            ("ssh://git@host:2222/o/r", Some("https://host/o/r")),
            ("https://host:8443/o/r", Some("https://host:8443/o/r")),
            ("C:/Users/x/remote", None),
            ("../remote.git", None),
            ("/srv/git/r.git", None),
            ("http://host/o/r", None),
            ("https://host/", None),
            ("https://host/a b", None),
        ];
        for (remote, want) in cases {
            assert_eq!(repo_url(remote).as_deref(), want, "{remote}");
        }
        assert_eq!(repo_url(&format!("https://h/{}", "a".repeat(600))), None);
    }

    #[test]
    fn the_card_shows_what_the_settings_allow() {
        let full = activity(&card(), false);
        assert_eq!(
            full,
            json!({
                "details": "In Atoma",
                "state": "Working on main.rs:8:12",
                "assets": {
                    "large_image": "atoma-code", "large_text": "Atoma Code",
                    "small_image": "rust", "small_text": "Rust",
                },
                "buttons": [{"label": "View Repository", "url": "https://github.com/o/r"}],
            })
        );

        let with = |change: fn(&mut Card)| {
            let mut c = card();
            change(&mut c);
            activity(&c, false)
        };
        assert_eq!(
            with(|c| c.show.position = false)["state"],
            "Working on main.rs"
        );
        assert_eq!(with(|c| c.show.file = false)["state"], "Working in Rust");
        let bare = with(|c| {
            c.show.file = false;
            c.show.language = false;
            c.show.folder = false;
            c.show.repository = false;
        });
        assert_eq!(
            bare,
            json!({
                "state": "Working on a file",
                "assets": {"large_image": "atoma-code", "large_text": "Atoma Code"},
            })
        );
        // No file, or no change for a while: idling, with no language.
        assert_eq!(with(|c| c.file = None)["state"], "Idling...");
        let idle = activity(&card(), true);
        assert_eq!(idle["state"], "Idling...");
        assert_eq!(
            idle["assets"],
            json!({"large_image": "atoma-code", "large_text": "Atoma Code"})
        );
        assert_eq!(idle["details"], "In Atoma");
        // One character is no hover text for Discord; a long name is cut.
        let c = with(|c| c.file = Some(("a.c".into(), language(Path::new("a.c")))));
        assert_eq!(c["assets"]["small_text"], "C language");
        let long = with(|c| c.folder = Some("x".repeat(300)));
        assert_eq!(long["details"].as_str().unwrap().chars().count(), 128);
    }

    /// Discord, for a test: keeps what is written to it and answers each frame.
    struct Fake {
        written: Arc<Mutex<Vec<u8>>>,
        answers: Vec<u8>,
    }

    impl Write for Fake {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.written.lock().unwrap().extend(buf);
            write_frame(&mut self.answers, FRAME, &json!({"evt": null})).unwrap();
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Read for Fake {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(self.answers.len());
            buf[..n].copy_from_slice(&self.answers[..n]);
            self.answers.drain(..n);
            Ok(n)
        }
    }

    #[test]
    fn the_worker_shakes_hands_shows_the_card_and_clears_it() {
        let written = Arc::new(Mutex::new(Vec::new()));
        let (cards, rx) = channel();
        let (notes, lines) = channel();
        let pipe = written.clone();
        let worker = std::thread::spawn(move || {
            work(rx, notes, 1_700_000_000_000, move || {
                let mut p = Fake {
                    written: pipe.clone(),
                    answers: Vec::new(),
                };
                hello(&mut p)?;
                Ok(Box::new(p) as Box<dyn Pipe>)
            })
        });
        cards.send(Some(card())).unwrap();
        cards.send(None).unwrap();
        drop(cards);
        worker.join().unwrap();

        let bytes = written.lock().unwrap().clone();
        let mut rest = bytes.as_slice();
        let (op, hello) = read_frame(&mut rest).unwrap();
        assert_eq!(
            (op, &hello),
            (HANDSHAKE, &json!({"v": 1, "client_id": CLIENT_ID}))
        );
        let (op, set) = read_frame(&mut rest).unwrap();
        assert_eq!((op, set["cmd"].as_str()), (FRAME, Some("SET_ACTIVITY")));
        let shown = &set["args"]["activity"];
        assert_eq!(shown["state"], "Working on main.rs:8:12");
        assert_eq!(shown["timestamps"]["start"], 1_700_000_000_000u64);
        assert_eq!(set["args"]["pid"], std::process::id());
        let (_, clear) = read_frame(&mut rest).unwrap();
        assert_eq!(clear["args"], json!({"pid": std::process::id()}));
        assert!(rest.is_empty(), "{rest:?}");
        assert_eq!(
            lines.try_iter().collect::<Vec<_>>(),
            ["Discord: connected."]
        );
    }

    /// A pipe that answers from `.0` whatever is written to it.
    struct Canned(io::Cursor<Vec<u8>>);

    impl Read for Canned {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Write for Canned {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_refusal_is_not_lost_behind_pipes_that_are_not_there() {
        // Pipe 0 closes on the handshake with a message, as Discord does for a bad id.
        let refused = connect_with(|n| {
            if n > 0 {
                return Err(io::ErrorKind::NotFound.into());
            }
            let mut answers = Vec::new();
            write_frame(
                &mut answers,
                2,
                &json!({"code": 4000, "message": "Invalid Client ID"}),
            )
            .unwrap();
            Ok(Box::new(Canned(io::Cursor::new(answers))) as Box<dyn Pipe>)
        });
        let e = refused.err().expect("refused");
        assert_eq!(e.to_string(), "Invalid Client ID");
        // No pipe at all: Discord isn't running, which the worker doesn't report.
        let none = connect_with(|_| Err(io::ErrorKind::NotFound.into()));
        assert_eq!(none.err().map(|e| e.kind()), Some(io::ErrorKind::NotFound));
    }

    /// Against the Discord app running on this computer:
    /// `cargo test -p atomacode real_discord -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the Discord app running on this computer"]
    fn real_discord_takes_the_card_and_clears_it() {
        let mut p = connect().expect("Discord's pipe answered the handshake");
        let mut a = activity(&card(), false);
        a["timestamps"] = json!({"start": Presence::default().started});
        let shown = set_activity(&mut p, Some(&a), 1).expect("Discord took the card");
        println!("Discord's answer: {shown}");
        assert_eq!(shown["cmd"], "SET_ACTIVITY");
        assert_eq!(shown["data"]["state"], "Working on main.rs:8:12");
        let cleared = set_activity(&mut p, None, 2).expect("Discord cleared the card");
        println!("Discord's answer to the clear: {cleared}");
    }
}
