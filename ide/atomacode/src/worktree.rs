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

/// Applies the worktree's changes since `base` to `folder`: one `git apply`, so either all of
/// it goes in or nothing changes. Returns how many files changed.
pub fn apply(folder: &Path, work: &Path, base: &str, id: &str) -> Result<usize, String> {
    let mut ck = Checkpoints::open(work, id).ok_or("The worktree is gone")?;
    let now = ck.snapshot("apply to folder")?;
    if now == base {
        return Ok(0);
    }
    let root = text(git(work, &["rev-parse", "--show-toplevel"])?);
    let patch = git(
        Path::new(&root),
        &["diff", "--binary", "--no-renames", "--no-color", base, &now],
    )?;
    if patch.is_empty() {
        return Ok(0);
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
    Ok(files)
}

/// Removes the worktree and its files, and git's record of it.
pub fn remove(folder: &Path, work: &Path) -> Result<(), String> {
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

        assert_eq!(apply(&main, &work, &base, "t1").unwrap(), 3);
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

        remove(&main, &work).unwrap();
        assert!(!work.exists());
        let list = text(git(&main, &["worktree", "list"]).unwrap());
        assert_eq!(list.lines().count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }
}
