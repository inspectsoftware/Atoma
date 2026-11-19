//! GitHub through the user's own `gh` CLI (ADR 0026): the folder's pull requests and
//! issues, with their checks, read on a worker thread. No token of Atoma Code's own: `gh`
//! is logged in or it isn't.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{Receiver, channel};

use serde::Deserialize;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Author {
    #[serde(default)]
    pub login: String,
}

/// One check of a pull request, as `statusCheckRollup` gives it: a check run has a
/// `conclusion`, a commit status a `state`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Check {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub conclusion: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    Pending,
}

impl Check {
    pub fn verdict(&self) -> Verdict {
        let word = self
            .conclusion
            .as_deref()
            .or(self.state.as_deref())
            .unwrap_or("")
            .to_ascii_uppercase();
        match word.as_str() {
            "SUCCESS" | "NEUTRAL" | "SKIPPED" => Verdict::Pass,
            "FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED"
            | "STARTUP_FAILURE" => Verdict::Fail,
            _ => Verdict::Pending,
        }
    }

    pub fn label(&self) -> &str {
        self.name
            .as_deref()
            .or(self.context.as_deref())
            .unwrap_or("check")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pull {
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub author: Author,
    #[serde(default)]
    pub head_ref_name: String,
    #[serde(default)]
    pub head_ref_oid: String,
    #[serde(default)]
    pub is_draft: bool,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub status_check_rollup: Vec<Check>,
}

impl Pull {
    /// The pull request's checks as one verdict: any failure fails, then any pending.
    pub fn verdict(&self) -> Option<Verdict> {
        let v: Vec<Verdict> = self
            .status_check_rollup
            .iter()
            .map(Check::verdict)
            .collect();
        if v.is_empty() {
            None
        } else if v.contains(&Verdict::Fail) {
            Some(Verdict::Fail)
        } else if v.contains(&Verdict::Pending) {
            Some(Verdict::Pending)
        } else {
            Some(Verdict::Pass)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Issue {
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub author: Author,
    #[serde(default)]
    pub url: String,
}

/// What a refresh read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inbox {
    pub pulls: Vec<Pull>,
    pub issues: Vec<Issue>,
}

const PULL_FIELDS: &str =
    "number,title,author,headRefName,headRefOid,isDraft,url,statusCheckRollup";

fn gh(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = crate::proc::command("gh").map_err(|_| {
        "The GitHub CLI (gh) isn't installed: get it from cli.github.com".to_owned()
    })?;
    cmd.args(args)
        .current_dir(dir)
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut p = crate::proc::Proc::spawn(cmd).map_err(|e| format!("Couldn't run gh: {e}"))?;
    let mut err_pipe = p.child().stderr.take();
    let err = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(e) = &mut err_pipe {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let mut out = String::new();
    if let Some(o) = &mut p.child().stdout {
        let _ = o.read_to_string(&mut out);
    }
    let status = p.child().wait().map_err(|e| e.to_string())?;
    let err = err.join().unwrap_or_default();
    if status.success() {
        Ok(out)
    } else {
        let first = err
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("gh failed");
        Err(format!("gh: {first}"))
    }
}

/// Parses `gh pr list --json …` and `gh issue list --json …`.
pub fn parse(pulls: &str, issues: &str) -> Result<Inbox, String> {
    Ok(Inbox {
        pulls: serde_json::from_str(pulls).map_err(|e| format!("gh's pull requests: {e}"))?,
        issues: serde_json::from_str(issues).map_err(|e| format!("gh's issues: {e}"))?,
    })
}

/// Reads the folder's open pull requests and issues on a thread; the answer comes once.
pub fn refresh(dir: PathBuf, ctx: Option<egui::Context>) -> Receiver<Result<Inbox, String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let r = gh(
            &dir,
            &["pr", "list", "--limit", "30", "--json", PULL_FIELDS],
        )
        .and_then(|p| {
            gh(
                &dir,
                &[
                    "issue",
                    "list",
                    "--limit",
                    "30",
                    "--json",
                    "number,title,author,url",
                ],
            )
            .and_then(|i| parse(&p, &i))
        });
        let _ = tx.send(r);
        if let Some(c) = ctx {
            c.request_repaint();
        }
    });
    rx
}

/// The prompt that asks an agent to fix a pull request's failing checks.
pub fn fix_prompt(p: &Pull) -> String {
    let failing: Vec<&str> = p
        .status_check_rollup
        .iter()
        .filter(|c| c.verdict() == Verdict::Fail)
        .map(Check::label)
        .collect();
    format!(
        "CI fails on pull request #{} ({}), branch {}, commit {}: {}.\n\nFind out why with \
         `gh pr checks {}` and `gh run view --log-failed`, fix it on that branch, run the \
         failing checks locally where you can, then commit and push.",
        p.number,
        p.title,
        p.head_ref_name,
        p.head_ref_oid.chars().take(7).collect::<String>(),
        failing.join(", "),
        p.number
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gh_json_reads_and_checks_add_up() {
        let pulls = r#"[{"number":7,"title":"Shop","author":{"login":"ana"},"headRefName":"shop",
            "headRefOid":"abcdef123","isDraft":false,"url":"https://github.com/o/r/pull/7",
            "statusCheckRollup":[{"name":"build","status":"COMPLETED","conclusion":"SUCCESS"},
            {"name":"test","status":"COMPLETED","conclusion":"FAILURE"},
            {"context":"lint","state":"PENDING"}]}]"#;
        let issues = r#"[{"number":3,"title":"Crash","author":{"login":"bo"},"url":"u"}]"#;
        let inbox = parse(pulls, issues).unwrap();
        assert_eq!(inbox.pulls[0].verdict(), Some(Verdict::Fail));
        assert_eq!(inbox.pulls[0].status_check_rollup[2].label(), "lint");
        assert_eq!(inbox.issues[0].author.login, "bo");
        let prompt = fix_prompt(&inbox.pulls[0]);
        assert!(prompt.contains("#7") && prompt.contains("test") && !prompt.contains("build,"));
        assert!(parse("not json", "[]").is_err());
    }
}
