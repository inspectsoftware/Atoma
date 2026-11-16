//! A thread's own git worktree (ADR 0016): the agent works there, and its work comes back to
//! the main folder as one patch. Every call blocks briefly (git); they run on a user action.

use std::path::{Path, PathBuf};

use crate::checkpoint::{self, Checkpoints};
use crate::git::run_env;

fn git(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    run_env(dir, args, None, &[])
}

fn text(v: Vec<u8>) -> String {
    String::from_utf8_lossy(&v).trim().to_owned()
}

/// Makes a detached worktree of `folder`'s repository at `dir/<id>` holding exactly the
/// folder's files as they are now, uncommitted changes included. Returns the thread's folder
/// inside it and the base checkpoint its work is measured from.
pub fn create(folder: &Path, dir: &Path, id: &str) -> Result<(PathBuf, String), String> {
    let out = String::from_utf8_lossy(&git(folder, &["rev-parse", "--show-prefix"])?).into_owned();
    let prefix = out.trim();
    git(folder, &["rev-parse", "--verify", "-q", "HEAD"]).map_err(
        |_| "This repository has no commit yet, so there's nothing to branch a worktree from.",
    )?;
    // The base is the folder's bytes, not HEAD: then the patch back always matches them,
    // whatever checkout did to line endings, and uncommitted work comes along.
    let mut main = Checkpoints::open(folder, id).ok_or("The folder isn't in a repository")?;
    let base = main.snapshot("worktree base")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(id);
    let p = path.to_string_lossy().into_owned();
    git(folder, &["worktree", "add", "--detach", &p, "HEAD"])?;
    let work = if prefix.is_empty() {
        path.clone()
    } else {
        path.join(prefix)
    };
    let made = (|| {
        let mut wk = Checkpoints::open(&work, id).ok_or("The worktree isn't a repository")?;
        let checkout = wk.snapshot("worktree checkout")?;
        let root = PathBuf::from(text(git(&work, &["rev-parse", "--show-toplevel"])?));
        let differ: Vec<PathBuf> = checkpoint::changes(&root, &checkout, &base)?
            .into_iter()
            .map(|f| f.path)
            .collect();
        checkpoint::restore(&root, &base, &differ)?;
        git(folder, &["update-ref", &checkpoint::reference(id), &base])?;
        Ok::<(), String>(())
    })();
    if let Err(e) = made {
        let _ = git(folder, &["worktree", "remove", "--force", &p]);
        return Err(e);
    }
    Ok((work, base))
}

/// Said when the worktree's folder was deleted by hand.
pub const GONE: &str = "The worktree is gone: its folder was deleted. Remove forgets it.";

/// A snapshot of the worktree now, and its repository's top folder.
fn current(work: &Path, id: &str, why: &str) -> Result<(String, String), String> {
    if !work.is_dir() {
        return Err(GONE.into());
    }
    let mut ck = Checkpoints::open(work, id).ok_or(GONE)?;
    // The snapshot moves the thread's checkpoint ref to it, and every later checkpoint
    // chains on the ref, so git keeps it while the thread does.
    let now = ck.snapshot(why)?;
    let root = text(git(work, &["rev-parse", "--show-toplevel"])?);
    Ok((now, root))
}

/// How many files differ between `base` and the worktree as it is now: what Remove would
/// delete that was never applied.
pub fn unapplied(work: &Path, base: &str, id: &str) -> Result<usize, String> {
    let (now, root) = current(work, id, "before remove")?;
    if now == base {
        return Ok(0);
    }
    let raw = git(
        Path::new(&root),
        &[
            "diff-tree",
            "-r",
            "-z",
            "--no-renames",
            "--name-only",
            "--no-commit-id",
            base,
            &now,
        ],
    )?;
    Ok(raw.split(|&b| b == 0).filter(|p| !p.is_empty()).count())
}

/// Applies the worktree's changes since `base` to `folder`: one `git apply`, so either all of
/// it goes in or nothing changes. Returns how many files changed, and the snapshot applied:
/// the base the next Apply measures from.
pub fn apply(folder: &Path, work: &Path, base: &str, id: &str) -> Result<(usize, String), String> {
    let (now, root) = current(work, id, "apply to folder")?;
    if now == base {
        return Ok((0, now));
    }
    let patch = git(
        Path::new(&root),
        &["diff", "--binary", "--no-renames", "--no-color", base, &now],
    )?;
    if patch.is_empty() {
        return Ok((0, now));
    }
    let files = patch
        .split(|&b| b == b'\n')
        .filter(|l| l.starts_with(b"diff --git "))
        .count();
    let main_root = text(git(folder, &["rev-parse", "--show-toplevel"])?);
    run_env(
        Path::new(&main_root),
        &["apply", "--whitespace=nowarn", "-"],
        Some(patch),
        &[],
    )
    .map_err(|e| {
        format!("The worktree's changes don't apply to the folder: {e}. Nothing changed.")
    })?;
    Ok((files, now))
}

/// The top folder of the linked worktree (never the main one) that holds `work`, from git's
/// list, whether `work` still exists or not.
fn registered_root(folder: &Path, work: &Path) -> Option<String> {
    let list = text(git(folder, &["worktree", "list", "--porcelain"]).ok()?);
    // Windows paths: git writes `/`, and case doesn't matter.
    let norm = |p: &str| p.replace('\\', "/").trim_end_matches('/').to_lowercase();
    let w = norm(&work.to_string_lossy());
    list.lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        // The first is the main worktree: the folder itself.
        .skip(1)
        .find(|r| {
            let r = norm(r);
            w == r || w.starts_with(&format!("{r}/"))
        })
        .map(str::to_owned)
}

/// Removes the worktree and its files, and git's record of it. A worktree whose folder was
/// deleted by hand only has its record pruned; if only the thread's subfolder of it was, the
/// rest of it is removed.
pub fn remove(folder: &Path, work: &Path) -> Result<(), String> {
    if !work.exists() {
        if let Some(root) = registered_root(folder, work).filter(|r| Path::new(r).exists()) {
            git(folder, &["worktree", "remove", "--force", &root])?;
        }
        let _ = git(folder, &["worktree", "prune"]);
        return Ok(());
    }
    let root = text(git(work, &["rev-parse", "--show-toplevel"])?);
    git(folder, &["worktree", "remove", "--force", &root])?;
    let _ = git(folder, &["worktree", "prune"]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worktree_applies_back_and_is_removed() {
        let d = std::env::temp_dir().join(format!("atomacode-wt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let main = d.join("main");
        std::fs::create_dir_all(&main).unwrap();
        git(&main, &["init", "-q"]).unwrap();
        git(&main, &["config", "core.autocrlf", "true"]).unwrap();
        git(&main, &["config", "user.name", "T"]).unwrap();
        git(&main, &["config", "user.email", "t@example.com"]).unwrap();
        std::fs::write(main.join("a.luau"), "one\r\ntwo\r\n").unwrap();
        std::fs::write(main.join("gone.luau"), "x\n").unwrap();
        git(&main, &["add", "."]).unwrap();
        git(&main, &["commit", "-q", "-m", "c"]).unwrap();
        let head = text(git(&main, &["rev-parse", "HEAD"]).unwrap());

        // Uncommitted work in the folder comes along, byte for byte.
        std::fs::write(main.join("draft.luau"), "not committed\n").unwrap();
        let (work, base) = create(&main, &d.join("wts"), "t1").unwrap();
        for f in ["a.luau", "gone.luau", "draft.luau"] {
            assert_eq!(
                std::fs::read(work.join(f)).unwrap(),
                std::fs::read(main.join(f)).unwrap(),
                "{f}"
            );
        }
        // The "agent" edits, adds a binary file and deletes one, in the worktree.
        std::fs::write(work.join("a.luau"), "one\r\nTWO\r\n").unwrap();
        std::fs::write(work.join("img.bin"), [0u8, 1, 2, 255, 13, 10]).unwrap();
        std::fs::remove_file(work.join("gone.luau")).unwrap();
        // Nothing reached the main folder yet.
        assert_eq!(
            std::fs::read(main.join("a.luau")).unwrap(),
            b"one\r\ntwo\r\n"
        );

        // The agent's session has its checkpoints open from before the Apply.
        let mut session = Checkpoints::open(&work, "t1").unwrap();
        assert_eq!(unapplied(&work, &base, "t1").unwrap(), 3);
        let (n, first) = apply(&main, &work, &base, "t1").unwrap();
        assert_eq!(n, 3);
        assert_eq!(
            std::fs::read(main.join("a.luau")).unwrap(),
            b"one\r\nTWO\r\n"
        );
        assert_eq!(
            std::fs::read(main.join("img.bin")).unwrap(),
            [0u8, 1, 2, 255, 13, 10]
        );
        assert!(!main.join("gone.luau").exists());
        // The main branch and HEAD didn't move; the work is uncommitted in the folder.
        assert_eq!(text(git(&main, &["rev-parse", "HEAD"]).unwrap()), head);
        // The applied snapshot is where the thread's ref points, so git keeps it.
        let reference = checkpoint::reference("t1");
        assert_eq!(text(git(&main, &["rev-parse", &reference]).unwrap()), first);
        assert_eq!(unapplied(&work, &first, "t1").unwrap(), 0);

        // Another turn, then Apply again: only what changed since goes, and it applies.
        std::fs::write(work.join("a.luau"), "one\r\nTWO\r\nthree\r\n").unwrap();
        // CRLF, so the folder's autocrlf leaves the new file's bytes as they are.
        std::fs::write(work.join("b.luau"), "b\r\n").unwrap();
        let turn = session.snapshot("after turn").unwrap();
        // The session's checkpoint chains on the applied one, which stays reachable.
        let chained = git(&main, &["merge-base", "--is-ancestor", &first, &turn]);
        assert!(chained.is_ok(), "{chained:?}");
        assert_eq!(unapplied(&work, &first, "t1").unwrap(), 2);
        // Measured from the first base, the same work no longer applies: the bug fixed here.
        assert!(apply(&main, &work, &base, "t1").is_err());
        let (n, second) = apply(&main, &work, &first, "t1").unwrap();
        assert_eq!(n, 2);
        assert_eq!(
            std::fs::read(main.join("a.luau")).unwrap(),
            b"one\r\nTWO\r\nthree\r\n"
        );
        assert_eq!(std::fs::read(main.join("b.luau")).unwrap(), b"b\r\n");
        assert!(
            main.join("img.bin").exists(),
            "the first Apply's work stays"
        );
        // Nothing new: a third Apply sends nothing and keeps the base.
        assert_eq!(
            apply(&main, &work, &second, "t1").unwrap(),
            (0, second.clone())
        );

        // A main-folder change in the same lines: all or nothing, as before.
        std::fs::write(main.join("b.luau"), "mine\n").unwrap();
        std::fs::write(work.join("b.luau"), "theirs\n").unwrap();
        std::fs::write(work.join("c.luau"), "c\n").unwrap();
        let e = apply(&main, &work, &second, "t1").unwrap_err();
        assert!(e.ends_with("Nothing changed."), "{e}");
        assert_eq!(std::fs::read(main.join("b.luau")).unwrap(), b"mine\n");
        assert!(!main.join("c.luau").exists());

        remove(&main, &work).unwrap();
        assert!(!work.exists());
        let list = text(git(&main, &["worktree", "list"]).unwrap());
        assert_eq!(list.lines().count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A worktree whose folder was deleted by hand: Apply says so, and Remove forgets it.
    #[test]
    fn a_worktree_deleted_by_hand_is_forgotten() {
        let d = std::env::temp_dir().join(format!("atomacode-wt-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let main = d.join("main");
        std::fs::create_dir_all(&main).unwrap();
        git(&main, &["init", "-q"]).unwrap();
        git(&main, &["config", "user.name", "T"]).unwrap();
        git(&main, &["config", "user.email", "t@example.com"]).unwrap();
        std::fs::write(main.join("a.luau"), "a\n").unwrap();
        git(&main, &["add", "."]).unwrap();
        git(&main, &["commit", "-q", "-m", "c"]).unwrap();
        let (work, base) = create(&main, &d.join("wts"), "t2").unwrap();
        std::fs::remove_dir_all(&work).unwrap();
        assert_eq!(apply(&main, &work, &base, "t2").unwrap_err(), GONE);
        assert_eq!(unapplied(&work, &base, "t2").unwrap_err(), GONE);
        remove(&main, &work).unwrap();
        let list = text(git(&main, &["worktree", "list"]).unwrap());
        assert_eq!(list.lines().count(), 1, "{list}");

        // A thread in a subfolder: only that subfolder is deleted, the worktree around it
        // goes too.
        std::fs::create_dir_all(main.join("sub")).unwrap();
        std::fs::write(main.join("sub").join("s.luau"), "s\n").unwrap();
        git(&main, &["add", "."]).unwrap();
        git(&main, &["commit", "-q", "-m", "sub"]).unwrap();
        let (work, _) = create(&main.join("sub"), &d.join("wts"), "t3").unwrap();
        assert!(work.ends_with("t3/sub"), "{}", work.display());
        std::fs::remove_dir_all(&work).unwrap();
        assert!(d.join("wts").join("t3").exists());
        remove(&main, &work).unwrap();
        assert!(!d.join("wts").join("t3").exists());
        let list = text(git(&main, &["worktree", "list"]).unwrap());
        assert_eq!(list.lines().count(), 1, "{list}");
        let _ = std::fs::remove_dir_all(&d);
    }
}
