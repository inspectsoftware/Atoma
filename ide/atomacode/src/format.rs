//! Format document with an external program: StyLua (ADR 0012 decision 10), or a formatter
//! an extension names (ADR 0020 decision 3).

use std::io::{Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::proc::{self, Proc};

/// How long a formatter may take before it is killed and the buffer is left alone.
const TIMEOUT: Duration = Duration::from_secs(5);

/// `[format]` settings.
#[derive(Clone, Debug, PartialEq)]
pub struct FormatSettings {
    /// Format before an explicit save (Ctrl+S), not before auto-saves.
    pub on_save: bool,
    /// The StyLua program: a name on `PATH` or a path.
    pub stylua: String,
}

impl Default for FormatSettings {
    fn default() -> Self {
        FormatSettings {
            on_save: false,
            stylua: "stylua".into(),
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    on_save: Option<bool>,
    stylua: Option<String>,
}

/// `[format]` from the settings; a bad table keeps the defaults and is reported.
pub fn from_settings(table: Option<&toml::Table>) -> (FormatSettings, Vec<String>) {
    let mut s = FormatSettings::default();
    let Some(t) = table else {
        return (s, Vec::new());
    };
    match toml::Value::Table(t.clone()).try_into::<Table>() {
        Ok(t) => {
            s.on_save = t.on_save.unwrap_or(false);
            if let Some(p) = t.stylua.filter(|p| !p.trim().is_empty()) {
                s.stylua = p;
            }
            (s, Vec::new())
        }
        Err(e) => (s, vec![format!("[format]: {}", e.message().trim())]),
    }
}

/// Why formatting did not happen.
#[derive(Debug, PartialEq)]
pub enum Error {
    /// The program was not found.
    Missing,
    /// It ran and failed, or timed out: the first line of what it said.
    Failed(String),
}

/// StyLua's arguments: the text on stdin, and the nearest `stylua.toml` up from the file's
/// folder.
pub const STYLUA_ARGS: [&str; 2] = ["--search-parent-directories", "-"];

/// `text` through a formatter that reads it on stdin and writes the result to stdout
/// (StyLua, and the formatters extensions name, ADR 0020). It runs in `file`'s folder, so
/// the project's own configuration applies.
pub fn run<S: AsRef<std::ffi::OsStr>>(
    program: &str,
    args: &[S],
    file: &Path,
    text: &str,
) -> Result<String, Error> {
    if proc::find(program).is_none() {
        return Err(Error::Missing);
    }
    let mut cmd = proc::command(program).map_err(Error::Failed)?;
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = file.parent().filter(|d| d.is_dir()) {
        cmd.current_dir(dir);
    }
    let mut p = Proc::spawn(cmd).map_err(|e| Error::Failed(e.to_string()))?;
    let mut stdin = p.child().stdin.take();
    let input = text.as_bytes().to_vec();
    // Written on its own thread, so a full stdout pipe can't block both sides.
    std::thread::spawn(move || {
        if let Some(s) = &mut stdin {
            let _ = s.write_all(&input);
        }
    });
    let reader = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut v = Vec::new();
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut v);
            }
            v
        })
    };
    let out = reader(p.child().stdout.take().map(|r| Box::new(r) as _));
    let err = reader(p.child().stderr.take().map(|r| Box::new(r) as _));
    let start = Instant::now();
    let status = p.stop(TIMEOUT);
    if start.elapsed() >= TIMEOUT {
        return Err(Error::Failed(format!(
            "it took over {} s and was stopped",
            TIMEOUT.as_secs()
        )));
    }
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    match status {
        Some(s) if s.success() => {
            String::from_utf8(out).map_err(|_| Error::Failed("its output isn't UTF-8".into()))
        }
        _ => {
            let err = String::from_utf8_lossy(&err);
            let first = err.lines().map(str::trim).find(|l| !l.is_empty());
            Err(Error::Failed(
                first.unwrap_or("it exited with an error").to_owned(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings() {
        assert_eq!(from_settings(None), (FormatSettings::default(), vec![]));
        let t: toml::Table = toml::from_str("on_save = true\nstylua = 'C:/x/stylua.exe'").unwrap();
        let (s, p) = from_settings(Some(&t));
        assert!(s.on_save && s.stylua == "C:/x/stylua.exe" && p.is_empty());
        let t: toml::Table = toml::from_str("on_sav = true").unwrap();
        let (s, p) = from_settings(Some(&t));
        assert_eq!(s, FormatSettings::default());
        assert!(
            p[0].starts_with("[format]: unknown field `on_sav`"),
            "{p:?}"
        );
    }

    /// Any program that reads the text on stdin and writes it to stdout can format. Git's
    /// `stripspace` stands in here for a formatter an extension names.
    #[test]
    fn a_formatter_is_any_stdin_to_stdout_program() {
        let file = Path::new("a.txt");
        assert_eq!(
            run("git", &["stripspace"], file, "a  \n\n\n\nb\n"),
            Ok("a\n\nb\n".to_owned())
        );
        match run("git", &["no-such-subcommand"], file, "x") {
            Err(Error::Failed(m)) => assert!(!m.is_empty()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn missing_program() {
        assert_eq!(
            run(
                "no-such-stylua-here",
                &STYLUA_ARGS,
                Path::new("a.luau"),
                "x"
            ),
            Err(Error::Missing)
        );
    }

    /// `ATOMACODE_STYLUA=... cargo test -p atomacode real_stylua -- --ignored`
    #[test]
    #[ignore]
    fn real_stylua_formats_with_the_projects_config_and_reports_errors() {
        let exe = std::env::var("ATOMACODE_STYLUA").expect("ATOMACODE_STYLUA");
        let root = crate::lsp::tests::temp_folder("stylua");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join("stylua.toml"),
            "indent_type = \"Spaces\"\nindent_width = 2\n",
        )
        .unwrap();
        let file = root.join("src").join("a.luau");
        assert_eq!(
            run(&exe, &STYLUA_ARGS, &file, "if x then\nprint(1)\nend\n").unwrap(),
            "if x then\n  print(1)\nend\n"
        );
        match run(&exe, &STYLUA_ARGS, &file, "local x = = 1\n") {
            Err(Error::Failed(m)) => assert!(m.contains("could not format"), "{m}"),
            r => panic!("{r:?}"),
        }
        // Larger than a pipe buffer both ways.
        let big = "local a = 1\n".repeat(20_000);
        assert_eq!(run(&exe, &STYLUA_ARGS, &file, &big).unwrap(), big);
    }
}
