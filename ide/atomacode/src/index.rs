//! The open folder's file list for Go to file (Ctrl+P, docs/ATOMACODE_DESIGN.md §4.24), and
//! the ignore-aware walk it shares with project search (§4.23).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

use ignore::WalkBuilder;
use ignore::overrides::OverrideBuilder;

use crate::commands::{fold, fold_query, fuzzy_chars};

/// A walk of `root` that skips what `.gitignore`, `.ignore` and `.git/info/exclude` exclude
/// (in a git repository or not) and the `.git` folder, but not other hidden files.
/// `include` and `exclude` are comma-separated globs (§4.23); a bad glob is an `Err`.
pub fn walker(root: &Path, include: &str, exclude: &str) -> Result<WalkBuilder, String> {
    let mut globs = OverrideBuilder::new(root);
    let split = |s: &str| {
        s.split(',')
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    for g in split(include) {
        globs.add(&g).map_err(|e| e.to_string())?;
    }
    for g in split(exclude) {
        globs.add(&format!("!{g}")).map_err(|e| e.to_string())?;
    }
    let globs = globs.build().map_err(|e| e.to_string())?;
    let mut w = WalkBuilder::new(root);
    w.hidden(false)
        .require_git(false)
        .overrides(globs)
        .filter_entry(|e| e.file_name() != ".git");
    Ok(w)
}

/// One file in the index.
pub struct Entry {
    pub path: PathBuf,
    /// The path relative to the folder, as shown.
    pub rel: String,
    /// `rel`, folded for matching.
    lower: Vec<char>,
    /// The char index in `rel` where the file name starts.
    pub name_at: usize,
}

impl Entry {
    pub fn new(root: &Path, path: PathBuf) -> Option<Self> {
        let rel = path.strip_prefix(root).ok()?.to_string_lossy().into_owned();
        let lower: Vec<char> = rel.chars().map(fold).collect();
        let name_at = lower
            .iter()
            .rposition(|&c| c == '/' || c == '\\')
            .map_or(0, |i| i + 1);
        Some(Entry {
            path,
            rel,
            lower,
            name_at,
        })
    }
}

/// The files whose path ends with `tail`, a path as a tool printed it (ADR 0021 decision 5):
/// `src/main.rs` finds `crates/app/src/main.rs`. Whole path parts only. Leading `.` and `..`
/// parts are dropped. `\` and `/` are the same, and so is letter case on Windows.
pub fn ending_with<'a>(entries: &'a [Entry], tail: &str) -> Vec<&'a Entry> {
    let norm = |s: &str| {
        let s = s.replace('\\', "/");
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    let tail = norm(tail);
    let parts: Vec<&str> = tail
        .split('/')
        .filter(|p| !matches!(*p, "" | "." | ".."))
        .collect();
    if parts.is_empty() {
        return Vec::new();
    }
    let tail = parts.join("/");
    let inner = format!("/{tail}");
    entries
        .iter()
        .filter(|e| {
            let rel = norm(&e.rel);
            rel == tail || rel.ends_with(&inner)
        })
        .collect()
}

fn build(root: &Path, seen: &AtomicUsize) -> Vec<Entry> {
    let Ok(w) = walker(root, "", "") else {
        return Vec::new();
    };
    let mut out: Vec<Entry> = w
        .build()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .filter_map(|e| {
            seen.fetch_add(1, Ordering::Relaxed);
            Entry::new(root, e.into_path())
        })
        .collect();
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    out
}

/// The files of the open folder, walked on a background thread when the folder opens and
/// kept current from watcher events: a removed path drops out at once, a new one starts a
/// fresh walk (so ignore rules apply to it).
pub struct FileIndex {
    root: PathBuf,
    entries: Vec<Entry>,
    building: Option<(Receiver<Vec<Entry>>, Arc<AtomicUsize>)>,
    /// Changes whenever `entries` does, so cached rankings know to redo.
    pub generation: u64,
}

impl FileIndex {
    pub fn new(root: PathBuf, ctx: &egui::Context) -> Self {
        let mut index = FileIndex {
            root,
            entries: Vec::new(),
            building: None,
            generation: 0,
        };
        index.rebuild(ctx);
        index
    }

    fn rebuild(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let seen = Arc::new(AtomicUsize::new(0));
        let (root, counter, ctx) = (self.root.clone(), seen.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(build(&root, &counter));
            ctx.request_repaint();
        });
        self.building = Some((rx, seen));
    }

    /// Takes a finished walk. Call once per frame.
    pub fn poll(&mut self) {
        if let Some((rx, _)) = &self.building
            && let Ok(entries) = rx.try_recv()
        {
            self.entries = entries;
            self.building = None;
            self.generation += 1;
        }
    }

    /// While a walk runs: the files seen so far.
    pub fn building(&self) -> Option<usize> {
        self.building
            .as_ref()
            .map(|(_, n)| n.load(Ordering::Relaxed))
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The watcher saw these paths change.
    pub fn on_changed(&mut self, paths: &[PathBuf], ctx: &egui::Context) {
        let mut new_file = false;
        let before = self.entries.len();
        for p in paths {
            if p.exists() {
                new_file |= p.is_file() && !self.entries.iter().any(|e| &e.path == p);
            } else {
                // A removed file, or a removed folder and everything in it.
                self.entries.retain(|e| !e.path.starts_with(p));
            }
        }
        if self.entries.len() != before {
            self.generation += 1;
        }
        if new_file && self.building.is_none() {
            self.rebuild(ctx);
        }
    }
}

/// Splits a trailing `:line` off a Go to file query: `init.luau:12` is `("init.luau", 12)`.
pub fn line_suffix(query: &str) -> (&str, Option<usize>) {
    match query.rsplit_once(':') {
        Some((q, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => {
            (q, n.parse().ok())
        }
        _ => (query, None),
    }
}

/// The best `limit` entries for `query`, best first, each with the matched char positions in
/// its `rel`. A match inside the file name ranks above one that needs the folders; ties go to
/// the shorter path, then the path in order.
pub fn rank(entries: &[Entry], query: &str, limit: usize) -> Vec<(usize, Vec<usize>)> {
    const NAME_BONUS: i32 = 1000;
    let q = fold_query(query);
    let mut pos = Vec::new();
    let score = |e: &Entry, pos: &mut Vec<usize>| -> Option<i32> {
        if let Some(s) = fuzzy_chars(&q, &e.lower[e.name_at..], pos) {
            pos.iter_mut().for_each(|p| *p += e.name_at);
            return Some(s + NAME_BONUS);
        }
        fuzzy_chars(&q, &e.lower, pos)
    };
    let mut hits: Vec<(i32, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| score(e, &mut pos).map(|s| (s, i)))
        .collect();
    let order = |a: &(i32, usize), b: &(i32, usize)| {
        let (ea, eb) = (&entries[a.1], &entries[b.1]);
        b.0.cmp(&a.0)
            .then(ea.lower.len().cmp(&eb.lower.len()))
            .then(ea.rel.cmp(&eb.rel))
    };
    if hits.len() > limit {
        hits.select_nth_unstable_by(limit, order);
        hits.truncate(limit);
    }
    hits.sort_by(order);
    hits.into_iter()
        .map(|(_, i)| {
            score(&entries[i], &mut pos);
            (i, pos.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{Duration, Instant};

    fn entries(root: &Path, rels: &[&str]) -> Vec<Entry> {
        rels.iter()
            .filter_map(|r| Entry::new(root, root.join(r)))
            .collect()
    }

    /// Roadmap M2b gate: Go to file under 8 ms per keystroke on 50,000 paths. Each keystroke
    /// is one `rank` call over every path, as the palette does when the query changes.
    /// `cargo test --release -p atomacode bench -- --ignored --nocapture --test-threads=1`
    #[test]
    #[ignore]
    fn bench_rank_50k_paths() {
        let root = Path::new("/project");
        let areas = [
            "src/server",
            "src/client",
            "src/shared",
            "packages",
            "tests",
        ];
        let parts = ["player", "combat", "inventory", "ui", "net", "data"];
        let rels: Vec<String> = (0..50_000)
            .map(|i| {
                format!(
                    "{}/{}_{}/{}{}.luau",
                    areas[i % 5],
                    parts[i / 5 % 6],
                    i / 30 % 40,
                    parts[i / 7 % 6],
                    i
                )
            })
            .collect();
        let rel_refs: Vec<&str> = rels.iter().map(String::as_str).collect();
        let e = entries(root, &rel_refs);
        let typed = "serverinventory123";
        let mut ms = Vec::new();
        for round in 0..3 {
            for k in 1..=typed.len() {
                let t = Instant::now();
                let rows = rank(&e, &typed[..k], 12);
                std::hint::black_box(&rows);
                if round > 0 {
                    ms.push(t.elapsed().as_secs_f64() * 1000.0);
                }
            }
        }
        ms.sort_by(f64::total_cmp);
        println!(
            "rank over {} paths, {} keystrokes: median {:.2} ms, p95 {:.2} ms, max {:.2} ms",
            e.len(),
            ms.len(),
            ms[ms.len() / 2],
            ms[ms.len() * 95 / 100],
            ms[ms.len() - 1]
        );
        assert!(ms[ms.len() - 1] < 8.0, "the 8 ms gate");
    }

    #[test]
    fn ranks_file_names_first_then_shorter_paths() {
        let root = Path::new("/p");
        let e = entries(
            root,
            &[
                "src/server/init.luau",
                "init.luau",
                "src/init/util.luau",
                "src/shared/initial_state.luau",
            ],
        );
        let names: Vec<&str> = rank(&e, "init", 10)
            .iter()
            .map(|(i, _)| e[*i].rel.as_str())
            .collect();
        assert_eq!(names[..2], ["init.luau", "src/server/init.luau"]);
        assert_eq!(
            names.last(),
            Some(&"src/init/util.luau"),
            "a folder-only match ranks last"
        );
        let (i, pos) = &rank(&e, "util", 1)[0];
        assert_eq!(
            (e[*i].rel.as_str(), e[*i].name_at),
            ("src/init/util.luau", 9)
        );
        assert_eq!(pos, &[9, 10, 11, 12], "positions index into rel");
        assert!(rank(&e, "zzz", 10).is_empty());
        assert_eq!(rank(&e, "lua", 2).len(), 2, "limited");
    }

    /// A path a tool printed from a sub-folder finds its file (ADR 0021 decision 5).
    #[test]
    fn a_printed_path_finds_the_file_it_ends() {
        let root = Path::new("/p");
        let entries: Vec<Entry> = [
            "src/main.rs",
            "crates/app/src/main.rs",
            "crates/app/src/lib.rs",
            "crates/app/src/domain.rs",
        ]
        .iter()
        .map(|r| Entry::new(root, root.join(r)).unwrap())
        .collect();
        let found = |tail: &str| -> Vec<String> {
            ending_with(&entries, tail)
                .iter()
                .map(|e| e.rel.replace('\\', "/"))
                .collect()
        };
        assert_eq!(found("src/lib.rs"), ["crates/app/src/lib.rs"]);
        assert_eq!(found("src\\lib.rs"), ["crates/app/src/lib.rs"]);
        assert_eq!(found("./src/lib.rs"), ["crates/app/src/lib.rs"]);
        assert_eq!(found("../app/src/lib.rs"), ["crates/app/src/lib.rs"]);
        // Two files end this way: both come back, and the caller says so.
        assert_eq!(found("src/main.rs").len(), 2);
        // Whole parts only: `main.rs` is not the end of `domain.rs`.
        assert_eq!(found("main.rs").len(), 2);
        assert!(found("ain.rs").is_empty());
        assert!(found("nope.rs").is_empty() && found("./").is_empty());
    }

    #[test]
    fn line_suffix_parses_only_digits() {
        assert_eq!(line_suffix("init.luau:12"), ("init.luau", Some(12)));
        assert_eq!(line_suffix("init.luau:"), ("init.luau:", None));
        assert_eq!(line_suffix("a:b"), ("a:b", None));
        assert_eq!(line_suffix("init"), ("init", None));
    }

    #[test]
    fn walks_with_ignore_rules_and_follows_changes() {
        let d = std::env::temp_dir().join(format!("atomacode-index-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("src")).unwrap();
        fs::create_dir_all(d.join("out")).unwrap();
        fs::create_dir_all(d.join(".git")).unwrap();
        fs::write(d.join(".gitignore"), "out/\n").unwrap();
        fs::write(d.join("src/a.luau"), "").unwrap();
        fs::write(d.join("out/gen.luau"), "").unwrap();
        fs::write(d.join(".git/HEAD"), "").unwrap();
        fs::write(d.join(".hidden.toml"), "").unwrap();
        let ctx = egui::Context::default();
        let mut index = FileIndex::new(d.clone(), &ctx);
        let wait = |index: &mut FileIndex| {
            let t = Instant::now();
            while index.building().is_some() && t.elapsed() < Duration::from_secs(10) {
                index.poll();
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait(&mut index);
        let rels = |index: &FileIndex| -> Vec<String> {
            index
                .entries()
                .iter()
                .map(|e| e.rel.replace('\\', "/"))
                .collect()
        };
        assert_eq!(rels(&index), [".gitignore", ".hidden.toml", "src/a.luau"]);
        let g = index.generation;
        fs::remove_file(d.join("src/a.luau")).unwrap();
        index.on_changed(&[d.join("src/a.luau")], &ctx);
        assert!(index.generation > g && !rels(&index).contains(&"src/a.luau".into()));
        fs::write(d.join("src/b.luau"), "").unwrap();
        index.on_changed(&[d.join("src/b.luau")], &ctx);
        wait(&mut index);
        assert!(rels(&index).contains(&"src/b.luau".into()));
        let _ = fs::remove_dir_all(&d);
    }
}
