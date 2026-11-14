//! File and folder operations behind the Files tree, its toolbar, the menus and the tab menu
//! (docs/ATOMACODE_DESIGN.md §4.32): create, rename, move, copy, delete to the Recycle Bin,
//! and reveal in the OS file manager. Every error is a sentence for the status bar.

use std::path::{Component, Path, PathBuf};

/// Checks a name typed into the tree. `nested` allows `a/b.luau`, creating the folders on
/// the way (new files and folders); a rename takes one name only.
pub fn check_name(name: &str, nested: bool) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give it a name.".into());
    }
    let parts: Vec<&str> = name.split(['/', '\\']).collect();
    if !nested && parts.len() > 1 {
        return Err("A name can't contain / or \\.".into());
    }
    for part in parts {
        if part.is_empty() || part == "." || part == ".." {
            return Err(format!("\"{name}\" isn't a valid name."));
        }
        if let Some(c) = part
            .chars()
            .find(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || c.is_control())
        {
            return Err(format!("A name can't contain {c:?}."));
        }
        // Windows drops these silently, so the file would get another name than typed.
        if part.ends_with(['.', ' ']) {
            return Err(format!("\"{part}\" can't end with a dot or a space."));
        }
    }
    Ok(())
}

/// `dir/name`, refusing names that would leave `dir`.
fn inside(dir: &Path, name: &str) -> Result<PathBuf, String> {
    check_name(name, true)?;
    let p = dir.join(name.trim());
    if p.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!("\"{name}\" isn't a valid name."));
    }
    Ok(p)
}

fn display(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

/// Creates an empty file `dir/name` (and any folders in `name`). Never overwrites.
pub fn create_file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let p = inside(dir, name)?;
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Couldn't create {name}: {e}"))?;
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&p)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!("{} already exists.", display(&p)),
            _ => format!("Couldn't create {}: {e}", display(&p)),
        })?;
    Ok(p)
}

/// Creates the folder `dir/name` (and any folders in `name`).
pub fn create_folder(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let p = inside(dir, name)?;
    if p.exists() {
        return Err(format!("{} already exists.", display(&p)));
    }
    std::fs::create_dir_all(&p).map_err(|e| format!("Couldn't create {}: {e}", display(&p)))?;
    Ok(p)
}

/// Renames `from` within its folder. A change of case only is allowed on case-insensitive
/// file systems, where the new name "exists" already.
pub fn rename(from: &Path, new_name: &str) -> Result<PathBuf, String> {
    check_name(new_name, false)?;
    let parent = from.parent().ok_or("Can't rename the folder's root.")?;
    let to = parent.join(new_name.trim());
    if to == from {
        return Ok(to);
    }
    let same_file = |a: &Path, b: &Path| matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y);
    if to.exists() && !same_file(from, &to) {
        return Err(format!("{} already exists.", display(&to)));
    }
    std::fs::rename(from, &to).map_err(|e| format!("Couldn't rename {}: {e}", display(from)))?;
    Ok(to)
}

/// Moves `src` into the folder `dir`, keeping its name. Moving to where it is already is a
/// no-op; a folder can't move into itself; an existing name is never overwritten.
pub fn move_into(src: &Path, dir: &Path) -> Result<PathBuf, String> {
    let name = src.file_name().ok_or("Can't move the folder's root.")?;
    let to = dir.join(name);
    if to == src {
        return Ok(to);
    }
    if dir.starts_with(src) {
        return Err(format!("Can't move {} into itself.", display(src)));
    }
    if to.exists() {
        return Err(format!("{} already exists there.", display(&to)));
    }
    // shortcut: a rename only, so a move to another drive fails with the OS error; copy then
    // delete if moves across drives are needed (the tree only moves inside one folder).
    std::fs::rename(src, &to).map_err(|e| format!("Couldn't move {}: {e}", display(src)))?;
    Ok(to)
}

/// Copies `src` (a file, or a folder with everything in it) into `dir`. A name already
/// taken gets ` copy`, then ` copy 2`, … before the extension. Returns the new path.
pub fn copy_into(src: &Path, dir: &Path) -> Result<PathBuf, String> {
    let name = src.file_name().ok_or("Can't copy the folder's root.")?;
    if src.is_dir() && dir.starts_with(src) {
        return Err(format!("Can't copy {} into itself.", display(src)));
    }
    let to = free_name(dir, &name.to_string_lossy(), src.is_dir());
    copy_tree(src, &to).map_err(|e| {
        // Don't leave half a copy behind.
        let _ = if to.is_dir() {
            std::fs::remove_dir_all(&to)
        } else {
            std::fs::remove_file(&to)
        };
        format!("Couldn't copy {}: {e}", display(src))
    })?;
    Ok(to)
}

/// `dir/name` if free, else `stem copy.ext`, `stem copy 2.ext`, …
fn free_name(dir: &Path, name: &str, is_dir: bool) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 && !is_dir => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1..)
        .map(|n| match n {
            1 => dir.join(format!("{stem} copy{ext}")),
            n => dir.join(format!("{stem} copy {n}{ext}")),
        })
        .find(|p| !p.exists())
        .expect("some copy name is free")
}

fn copy_tree(src: &Path, to: &Path) -> std::io::Result<()> {
    if !src.is_dir() {
        return std::fs::copy(src, to).map(|_| ());
    }
    std::fs::create_dir(to)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        copy_tree(&e.path(), &to.join(e.file_name()))?;
    }
    Ok(())
}

/// Moves `paths` to the Recycle Bin (the Trash on macOS and Linux).
pub fn trash(paths: &[PathBuf]) -> Result<(), String> {
    trash::delete_all(paths).map_err(|e| format!("Couldn't move to the Recycle Bin: {e}"))
}

/// Shows `path` selected in Explorer or Finder; on Linux opens its folder.
/// A hand-off to the OS file manager, not a child AtomaCode owns, so it doesn't go through
/// `proc.rs` and its kill-on-close job (ADR 0009): the window must outlive AtomaCode.
pub fn reveal(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let spawned = {
        use std::os::windows::process::CommandExt;
        // explorer parses its own command line: the path goes in quotes after the comma.
        std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let spawned = std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let spawned = std::process::Command::new("xdg-open")
        .arg(if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        })
        .spawn();
    spawned
        .map(drop)
        .map_err(|e| format!("Couldn't open the file manager: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Dir(PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn temp(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("atomacode-ops-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    #[test]
    fn names_are_checked() {
        assert!(check_name("main.luau", false).is_ok());
        assert!(check_name("src/util.luau", true).is_ok());
        assert!(
            check_name("src/util.luau", false).is_err(),
            "rename: one name"
        );
        for bad in ["", "  ", "..", "a/../b", "a:b", "x?", "trailing.", "a /b"] {
            assert!(check_name(bad, true).is_err(), "{bad:?}");
        }
    }

    /// Puts a real file in this machine's Recycle Bin or Trash, so it runs only by hand:
    /// `cargo test -p atomacode trash_ -- --ignored`.
    #[test]
    #[ignore]
    fn trash_removes_the_file() {
        let d = temp("trash");
        let f = create_file(&d.0, "atomacode-trash-test.txt").unwrap();
        trash(std::slice::from_ref(&f)).unwrap();
        assert!(!f.exists());
    }

    #[test]
    fn create_rename_move_copy() {
        let d = temp("crud");
        let f = create_file(&d.0, "src/a.luau").unwrap();
        assert!(f.is_file(), "folders on the way are made");
        assert!(create_file(&d.0, "src/a.luau").is_err(), "never overwrites");
        let dir = create_folder(&d.0, "lib").unwrap();
        assert!(create_folder(&d.0, "lib").is_err());

        let b = rename(&f, "b.luau").unwrap();
        assert!(b.is_file() && !f.exists());
        fs::write(d.0.join("src").join("c.luau"), "c").unwrap();
        assert!(rename(&b, "c.luau").is_err(), "an existing name is refused");
        assert_eq!(rename(&b, "b.luau").unwrap(), b, "same name: no-op");

        let moved = move_into(&b, &dir).unwrap();
        assert_eq!(moved, dir.join("b.luau"));
        assert!(!b.exists());
        assert!(move_into(&d.0.join("src"), &d.0.join("src")).is_err());
        let src = d.0.join("src");
        let inner = create_folder(&src, "inner").unwrap();
        assert!(move_into(&src, &inner).is_err(), "not into itself");

        fs::write(&moved, "bytes\r\n").unwrap();
        let c1 = copy_into(&moved, &dir).unwrap();
        let c2 = copy_into(&moved, &dir).unwrap();
        assert_eq!(c1, dir.join("b copy.luau"));
        assert_eq!(c2, dir.join("b copy 2.luau"));
        assert_eq!(fs::read(&c2).unwrap(), b"bytes\r\n");
        let tree = copy_into(&src, &d.0).unwrap();
        assert_eq!(tree, d.0.join("src copy"));
        assert_eq!(fs::read(tree.join("c.luau")).unwrap(), b"c");
        assert!(tree.join("inner").is_dir());
        assert!(copy_into(&src, &inner).is_err(), "not into itself");
    }
}
