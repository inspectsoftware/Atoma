//! Per-turn checkpoints (ADR 0016): the thread folder's files, byte for byte, as commits on
//! a hidden ref in the user's own repository, `refs/atomacode/checkpoints/<thread id>`.
//!
//! Each snapshot hashes the files with `--no-filters` (so CRLF, binary and attribute-filtered
//! files are kept exactly), builds a tree in a temporary index (`GIT_INDEX_FILE`), commits it
//! under AtomaCode's own identity and moves the ref. The user's index, branch and HEAD are
//! never read or written. Every call blocks: run them off the UI thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::git::run_env;

/// The identity checkpoint commits are made under, so a repository without `user.name`
/// still gets them.
const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "AtomaCode"),
    ("GIT_AUTHOR_EMAIL", "atomacode@localhost"),
    ("GIT_COMMITTER_NAME", "AtomaCode"),
    ("GIT_COMMITTER_EMAIL", "atomacode@localhost"),
];

const NO_BLOB: &str = "0000000000000000000000000000000000000000";

/// One file that differs between two checkpoints. `None` means the file wasn't there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiff {
    pub path: PathBuf,
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

/// What a turn's checkpoints say: the commits before and after it and the files that differ.
#[derive(Clone, Debug)]
pub struct Turn {
    pub before: String,
    pub after: String,
    pub files: Vec<FileDiff>,
    /// This turn made the repository's first AtomaCode ref: say once what they are.
    pub first: bool,
}

/// One thread's checkpoints.
pub struct Checkpoints {
    root: PathBuf,
    /// The thread folder inside the repository: `sub/`, or empty for the top.
    prefix: String,
    reference: String,
    /// Hashes of unchanged files, by repository path: (size, modified, blob).
    cache: HashMap<String, (u64, SystemTime, String)>,
    /// Whether a ref under `refs/atomacode/` existed when the thread started.
    had_refs: bool,
}

/// The hidden ref a thread's checkpoints hang from.
pub fn reference(thread_id: &str) -> String {
    format!("refs/atomacode/checkpoints/{thread_id}")
}

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    run_env(root, args, None, &[])
}

/// Drops a deleted thread's checkpoint ref (ADR 0022 decision 5); git's own clean-up then
/// frees what only that ref kept. Outside a repository there is nothing to drop.
pub fn forget(folder: &Path, thread_id: &str) {
    let _ = git(folder, &["update-ref", "-d", &reference(thread_id)]);
}

/// Whether a thread's checkpoint ref may exist, found by reading the repository's files: no
/// git runs, so it works in a folder that isn't trusted (ADR 0007, amended 2026-11-15). It
/// answers `true` when it can't tell (a reftable repository, a `packed-refs` it can't read).
pub fn ref_on_disk(folder: &Path, thread_id: &str) -> bool {
    let Some(dir) = folder.ancestors().find_map(git_dir) else {
        return false;
    };
    // A linked worktree's git dir names the shared one, where the refs are.
    let common = match std::fs::read_to_string(dir.join("commondir")) {
        Ok(c) => dir.join(c.trim()),
        Err(_) => dir,
    };
    let name = reference(thread_id);
    if common.join("reftable").exists() || common.join(&name).is_file() {
        return true;
    }
    match std::fs::read_to_string(common.join("packed-refs")) {
        Ok(packed) => packed
            .lines()
            .any(|l| l.split_once(' ').is_some_and(|(_, r)| r.trim_end() == name)),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

/// `dir`'s git dir: its `.git` folder, or where its `.git` file points.
fn git_dir(dir: &Path) -> Option<PathBuf> {
    let dot = dir.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = std::fs::read_to_string(&dot).ok()?;
    Some(dir.join(text.strip_prefix("gitdir:")?.trim()))
}

fn text(v: Vec<u8>) -> String {
    String::from_utf8_lossy(&v).trim().to_owned()
}

impl Checkpoints {
    /// `None` when `folder` isn't inside a git repository, or git is missing.
    pub fn open(folder: &Path, thread_id: &str) -> Option<Checkpoints> {
        let out = git(folder, &["rev-parse", "--show-toplevel", "--show-prefix"]).ok()?;
        let out = String::from_utf8_lossy(&out).into_owned();
        let mut lines = out.lines();
        let root = PathBuf::from(lines.next()?.trim());
        let prefix = lines.next().unwrap_or("").trim().to_owned();
        let reference = reference(thread_id);
        let had_refs = !git(
            &root,
            &[
                "for-each-ref",
                "--count=1",
                "--format=%(refname)",
                "refs/atomacode/",
            ],
        )
        .map(text)
        .unwrap_or_default()
        .is_empty();
        Some(Checkpoints {
            root,
            prefix,
            reference,
            cache: HashMap::new(),
            had_refs,
        })
    }

    /// Snapshots the folder's tracked and untracked (not ignored) files and returns the
    /// checkpoint commit. An unchanged tree returns the last checkpoint again.
    pub fn snapshot(&mut self, message: &str) -> Result<String, String> {
        let spec = if self.prefix.is_empty() {
            ".".to_owned()
        } else {
            self.prefix.clone()
        };
        let listed = git(
            &self.root,
            &[
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
                "--",
                &spec,
            ],
        )?;
        // Regular files only: no deleted ones, symlinks, submodules or folders. A path git
        // can't take on one line (a newline in it) is left out.
        let mut files: Vec<(String, u64, SystemTime, &'static str)> = Vec::new();
        for p in listed.split(|&b| b == 0).filter(|p| !p.is_empty()) {
            let Ok(path) = std::str::from_utf8(p) else {
                continue;
            };
            if path.contains('\n') || files.last().is_some_and(|f| f.0 == path) {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(self.root.join(path)) else {
                continue;
            };
            if !meta.file_type().is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            files.push((path.to_owned(), meta.len(), modified, mode(&meta)));
        }
        let fresh: Vec<&str> = files
            .iter()
            .filter(|(p, len, at, _)| {
                self.cache
                    .get(p)
                    .is_none_or(|(l, m, _)| l != len || m != at)
            })
            .map(|(p, ..)| p.as_str())
            .collect();
        if !fresh.is_empty() {
            let stdin = fresh.join("\n").into_bytes();
            let out = run_env(
                &self.root,
                &["hash-object", "-w", "--no-filters", "--stdin-paths"],
                Some(stdin),
                &[],
            )?;
            let shas = String::from_utf8_lossy(&out).into_owned();
            let shas: Vec<&str> = shas.lines().collect();
            if shas.len() != fresh.len() {
                return Err("git hash-object returned the wrong number of hashes".into());
            }
            let fresh: Vec<String> = fresh.iter().map(|s| s.to_string()).collect();
            for (p, sha) in fresh.iter().zip(shas) {
                if let Some((_, len, at, _)) = files.iter().find(|f| &f.0 == p) {
                    self.cache.insert(p.clone(), (*len, *at, sha.to_owned()));
                }
            }
        }
        let mut info = Vec::new();
        for (p, _, _, m) in &files {
            let sha = &self.cache[p].2;
            info.extend_from_slice(format!("{m} {sha}\t{p}").as_bytes());
            info.push(0);
        }
        let index = std::env::temp_dir().join(format!(
            "atomacode-checkpoint-{}-{}.idx",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let index_s = index.to_string_lossy().into_owned();
        let env = [("GIT_INDEX_FILE", index_s.as_str())];
        let tree = run_env(
            &self.root,
            &["update-index", "-z", "--add", "--index-info"],
            Some(info),
            &env,
        )
        .and_then(|_| run_env(&self.root, &["write-tree"], None, &env).map(text));
        let _ = std::fs::remove_file(&index);
        let tree = tree?;
        // The ref is read each time, not kept: another snapshot of the thread (Apply to
        // folder takes one, ADR 0016) may have moved it, and a checkpoint that didn't chain
        // on it would leave that one unreachable for `git gc`.
        let ref_tree = format!("{}^{{tree}}", self.reference);
        let head = git(&self.root, &["rev-parse", &self.reference, &ref_tree, "--"])
            .map(text)
            .ok()
            .and_then(|o| {
                let mut lines = o.lines();
                Some((lines.next()?.to_owned(), lines.next()?.to_owned()))
            });
        if let Some((commit, at)) = &head
            && *at == tree
        {
            return Ok(commit.clone());
        }
        let mut args = vec!["commit-tree", tree.as_str(), "-m", message];
        if let Some((h, _)) = &head {
            args.extend(["-p", h.as_str()]);
        }
        let commit = text(run_env(&self.root, &args, None, &IDENTITY)?);
        git(&self.root, &["update-ref", &self.reference, &commit])?;
        Ok(commit)
    }

    /// Snapshots after a turn and returns what changed since `before`. `first` is set once
    /// per repository: when this thread made its first AtomaCode ref.
    pub fn finish_turn(&mut self, before: String) -> Result<Turn, String> {
        let after = self.snapshot("after turn")?;
        let files = changes(&self.root, &before, &after)?;
        let first = !self.had_refs;
        self.had_refs = true;
        Ok(Turn {
            before,
            after,
            files,
            first,
        })
    }
}

#[cfg(unix)]
fn mode(meta: &std::fs::Metadata) -> &'static str {
    use std::os::unix::fs::PermissionsExt;
    if meta.permissions().mode() & 0o111 != 0 {
        "100755"
    } else {
        "100644"
    }
}

#[cfg(not(unix))]
fn mode(_: &std::fs::Metadata) -> &'static str {
    "100644"
}

/// Raw blobs by hash, through one `git cat-file --batch`.
fn blobs(root: &Path, shas: &[&str]) -> Result<HashMap<String, Vec<u8>>, String> {
    let mut out = HashMap::new();
    if shas.is_empty() {
        return Ok(out);
    }
    let stdin = shas.join("\n").into_bytes();
    let raw = run_env(root, &["cat-file", "--batch"], Some(stdin), &[])?;
    let mut at = 0;
    while at < raw.len() {
        let nl = raw[at..]
            .iter()
            .position(|&b| b == b'\n')
            .ok_or("cut-off cat-file output")?;
        let head = String::from_utf8_lossy(&raw[at..at + nl]).into_owned();
        at += nl + 1;
        let mut parts = head.split(' ');
        let sha = parts.next().unwrap_or("").to_owned();
        let size: usize = match (parts.next(), parts.next()) {
            (Some("blob"), Some(n)) => n.parse().map_err(|_| "bad cat-file size")?,
            _ => return Err(format!("cat-file: {head}")),
        };
        let body = raw.get(at..at + size).ok_or("cut-off cat-file body")?;
        out.insert(sha, body.to_vec());
        at += size + 1;
    }
    Ok(out)
}

/// The files that differ between two checkpoint commits, with their bytes on each side.
pub fn changes(root: &Path, before: &str, after: &str) -> Result<Vec<FileDiff>, String> {
    if before == after {
        return Ok(Vec::new());
    }
    let raw = git(
        root,
        &[
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--no-commit-id",
            before,
            after,
        ],
    )?;
    // `:old_mode new_mode old_sha new_sha status\0path\0`, repeated.
    let mut entries = Vec::new();
    let mut parts = raw.split(|&b| b == 0).filter(|p| !p.is_empty());
    while let (Some(meta), Some(path)) = (parts.next(), parts.next()) {
        let meta = String::from_utf8_lossy(meta).into_owned();
        let f: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
        if f.len() < 5 {
            continue;
        }
        let (old, new) = (f[2].to_owned(), f[3].to_owned());
        entries.push((String::from_utf8_lossy(path).into_owned(), old, new));
    }
    let wanted: Vec<&str> = entries
        .iter()
        .flat_map(|(_, a, b)| [a.as_str(), b.as_str()])
        .filter(|s| *s != NO_BLOB)
        .collect();
    let bytes = blobs(root, &wanted)?;
    let take = |sha: &str| (sha != NO_BLOB).then(|| bytes.get(sha).cloned()).flatten();
    Ok(entries
        .into_iter()
        .map(|(path, old, new)| FileDiff {
            path: root.join(&path),
            before: take(&old),
            after: take(&new),
        })
        .collect())
}

/// The repository's top folder for `folder`.
fn root_of(folder: &Path) -> Result<PathBuf, String> {
    git(folder, &["rev-parse", "--show-toplevel"]).map(|o| PathBuf::from(text(o)))
}

/// `abs`'s bytes in checkpoint `commit`; `None` when the commit doesn't have it.
pub fn file_at(folder: &Path, commit: &str, abs: &Path) -> Result<Option<Vec<u8>>, String> {
    let root = root_of(folder)?;
    let rel = abs
        .strip_prefix(&root)
        .map_err(|_| format!("{} is outside the repository", abs.display()))?
        .to_string_lossy()
        .replace('\\', "/");
    let tree = git(&root, &["ls-tree", "-z", "--full-tree", commit, "--", &rel])?;
    let Some(sha) = String::from_utf8_lossy(&tree)
        .split('\t')
        .next()
        .and_then(|m| m.split(' ').nth(2))
        .map(str::to_owned)
    else {
        return Ok(None);
    };
    Ok(blobs(&root, &[&sha])?.remove(&sha))
}

/// [`restore`] for a thread folder: finds its repository first.
pub fn restore_in(folder: &Path, commit: &str, paths: &[PathBuf]) -> Result<(), String> {
    restore(&root_of(folder)?, commit, paths)
}

/// Puts `paths` (absolute, inside `root`) back as they were in `commit`: written byte for
/// byte, or deleted when the commit doesn't have them. Files only; the conversation stays.
pub fn restore(root: &Path, commit: &str, paths: &[PathBuf]) -> Result<(), String> {
    let rel: Vec<String> = paths
        .iter()
        .filter_map(|p| p.strip_prefix(root).ok())
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .collect();
    let mut args = vec!["ls-tree", "-z", "--full-tree", commit, "--"];
    args.extend(rel.iter().map(String::as_str));
    let raw = git(root, &args)?;
    // `mode type sha\tpath\0`.
    let mut present: HashMap<String, String> = HashMap::new();
    for rec in raw.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let rec = String::from_utf8_lossy(rec).into_owned();
        if let Some((meta, path)) = rec.split_once('\t') {
            let sha = meta.split(' ').nth(2).unwrap_or("").to_owned();
            present.insert(path.to_owned(), sha);
        }
    }
    let shas: Vec<&str> = present.values().map(String::as_str).collect();
    let bytes = blobs(root, &shas)?;
    for p in &rel {
        let abs = root.join(p);
        match present.get(p) {
            Some(sha) => {
                let body = bytes
                    .get(sha)
                    .ok_or_else(|| format!("missing blob for {p}"))?;
                if let Some(dir) = abs.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| format!("{p}: {e}"))?;
                }
                crate::files::write_atomic(&abs, body).map_err(|e| format!("{p}: {e}"))?;
            }
            None => match std::fs::remove_file(&abs) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{p}: {e}")),
            },
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("atomacode-ck-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        git(&d, &["init", "-q"]).unwrap();
        git(&d, &["config", "core.autocrlf", "true"]).unwrap();
        git(&d, &["config", "user.name", "Test"]).unwrap();
        git(&d, &["config", "user.email", "t@example.com"]).unwrap();
        d
    }

    /// Roadmap M10: the user's index, tree and HEAD are unchanged after checkpointing, and a
    /// write straight to disk (no `fs/write_text_file`) still shows in the diff.
    #[test]
    fn checkpoints_leave_the_user_repo_alone_and_see_disk_writes() {
        let d = repo("alone");
        std::fs::write(d.join("a.luau"), "local a = 1\r\n").unwrap();
        git(&d, &["add", "a.luau"]).unwrap();
        git(&d, &["commit", "-q", "-m", "one"]).unwrap();
        std::fs::write(d.join("staged.luau"), "s\n").unwrap();
        git(&d, &["add", "staged.luau"]).unwrap();
        let state = || {
            (
                text(git(&d, &["rev-parse", "HEAD"]).unwrap()),
                text(git(&d, &["symbolic-ref", "HEAD"]).unwrap()),
                text(git(&d, &["ls-files", "-s"]).unwrap()),
                text(git(&d, &["status", "--porcelain"]).unwrap()),
            )
        };
        let was = state();
        let mut ck = Checkpoints::open(&d, "t1").unwrap();
        let before = ck.snapshot("before turn").unwrap();
        // The "agent" writes to disk itself.
        std::fs::write(d.join("a.luau"), "local a = 2\r\n").unwrap();
        std::fs::write(d.join("new.luau"), "n\n").unwrap();
        let turn = ck.finish_turn(before).unwrap();
        assert!(turn.first);
        let mut paths: Vec<_> = turn.files.iter().map(|f| f.path.clone()).collect();
        paths.sort();
        assert_eq!(paths, vec![d.join("a.luau"), d.join("new.luau")]);
        let a = turn
            .files
            .iter()
            .find(|f| f.path == d.join("a.luau"))
            .unwrap();
        assert_eq!(a.before.as_deref(), Some(&b"local a = 1\r\n"[..]));
        assert_eq!(a.after.as_deref(), Some(&b"local a = 2\r\n"[..]));
        let now = state();
        assert_eq!((was.0, was.1, was.2), (now.0, now.1, now.2));
        // The status differs only by the turn's own edits.
        assert!(now.3.contains("a.luau") && now.3.contains("new.luau"));
        // A second thread in the same repository doesn't get the notice again.
        let mut other = Checkpoints::open(&d, "t2").unwrap();
        let b = other.snapshot("before turn").unwrap();
        assert!(!other.finish_turn(b).unwrap().first);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A thread's checkpoint ref is found without git: loose, packed, from a subfolder and
    /// from a linked worktree; gone once it is dropped.
    #[test]
    fn a_checkpoint_ref_is_found_on_disk() {
        let d = repo("ondisk");
        std::fs::write(d.join("a.luau"), "a\n").unwrap();
        git(&d, &["add", "a.luau"]).unwrap();
        git(&d, &["commit", "-q", "-m", "one"]).unwrap();
        let sub = d.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let wt = d.with_extension("wt");
        let _ = std::fs::remove_dir_all(&wt);
        git(
            &d,
            &["worktree", "add", "-q", "--detach", &wt.to_string_lossy()],
        )
        .unwrap();
        let found = |id| [&d, &sub, &wt].map(|f| ref_on_disk(f, id));
        assert_eq!(found("t1"), [false; 3]);
        git(&d, &["update-ref", &reference("t1"), "HEAD"]).unwrap();
        assert_eq!(found("t1"), [true; 3], "loose");
        assert_eq!(found("t2"), [false; 3], "another thread's");
        git(&d, &["pack-refs", "--all"]).unwrap();
        assert!(!d.join(".git").join(reference("t1")).exists());
        assert_eq!(found("t1"), [true; 3], "packed");
        forget(&d, "t1");
        assert_eq!(found("t1"), [false; 3]);
        // Outside any repository there is none.
        let plain = d.with_extension("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert!(!ref_on_disk(&plain, "t1"));
        let _ = git(
            &d,
            &["worktree", "remove", "--force", &wt.to_string_lossy()],
        );
        for f in [&d, &wt, &plain] {
            let _ = std::fs::remove_dir_all(f);
        }
    }

    /// Roadmap M10: restore is byte-exact for CRLF, binary, deleted and new files.
    #[test]
    fn restore_is_byte_exact() {
        let d = repo("restore");
        std::fs::create_dir_all(d.join("sub")).unwrap();
        let crlf = b"one\r\ntwo\r\nmixed\n".to_vec();
        let binary: Vec<u8> = (0..=255u8).chain([0, 0, 13, 10, 26]).collect();
        std::fs::write(d.join("crlf.luau"), &crlf).unwrap();
        std::fs::write(d.join("sub/blob.bin"), &binary).unwrap();
        std::fs::write(d.join("gone.luau"), "keep me\n").unwrap();
        let mut ck = Checkpoints::open(&d, "r").unwrap();
        let before = ck.snapshot("before turn").unwrap();
        std::fs::write(d.join("crlf.luau"), "rewritten\n").unwrap();
        std::fs::write(d.join("sub/blob.bin"), b"\x00changed").unwrap();
        std::fs::remove_file(d.join("gone.luau")).unwrap();
        std::fs::write(d.join("sub/new.luau"), "made by the turn\n").unwrap();
        let turn = ck.finish_turn(before.clone()).unwrap();
        assert_eq!(turn.files.len(), 4);
        let gone = turn
            .files
            .iter()
            .find(|f| f.path == d.join("gone.luau"))
            .unwrap();
        assert!(gone.after.is_none());
        let made = turn
            .files
            .iter()
            .find(|f| f.path == d.join("sub/new.luau"))
            .unwrap();
        assert!(made.before.is_none());
        let paths: Vec<PathBuf> = turn.files.iter().map(|f| f.path.clone()).collect();
        restore(&d, &before, &paths).unwrap();
        assert_eq!(std::fs::read(d.join("crlf.luau")).unwrap(), crlf);
        assert_eq!(std::fs::read(d.join("sub/blob.bin")).unwrap(), binary);
        assert_eq!(std::fs::read(d.join("gone.luau")).unwrap(), b"keep me\n");
        assert!(!d.join("sub/new.luau").exists());
        // An unchanged folder reuses the last checkpoint instead of making another.
        let next = ck.snapshot("again").unwrap();
        assert_eq!(ck.snapshot("and again").unwrap(), next);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn no_repository_no_checkpoints() {
        let d = std::env::temp_dir().join(format!("atomacode-ck-none-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // Inside the temp folder git finds no repository (unless the temp folder is in one).
        if git(&d, &["rev-parse", "--show-toplevel"]).is_err() {
            assert!(Checkpoints::open(&d, "x").is_none());
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
