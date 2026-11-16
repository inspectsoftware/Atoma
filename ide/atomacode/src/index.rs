//! The open folder's file list for Go to file (Ctrl+P, docs/ATOMACODE_DESIGN.md §4.24), and
//! the ignore-aware walk it shares with project search (§4.23).

// The entries are boxed so a watcher batch's pass over them moves 8 bytes each, not 80
// (user study item B5, `bench_watcher_burst_250k_index`).
#![allow(clippy::vec_box)]

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};

use ignore::WalkBuilder;
use ignore::overrides::{Override, OverrideBuilder};

use crate::commands::{fold, fold_query, fuzzy_chars};
use crate::files::{Change, Class, Kind};

/// A walk of `root` that skips what `.gitignore`, `.ignore` and `.git/info/exclude` exclude
/// (in a git repository or not) and the `.git` folder, but not other hidden files.
/// `include` and `exclude` are comma-separated globs (§4.23); a bad glob is an `Err`.
pub fn walker(root: &Path, include: &str, exclude: &str) -> Result<WalkBuilder, String> {
    let globs = overrides(root, include, exclude)?;
    let mut w = WalkBuilder::new(root);
    w.hidden(false)
        .require_git(false)
        .overrides(globs)
        .filter_entry(|e| e.file_name() != ".git");
    Ok(w)
}

/// `include` and `exclude`, comma-separated globs in `.gitignore` syntax, as one matcher
/// relative to `root`: an `exclude` glob's match is `Match::Ignore`.
pub fn overrides(root: &Path, include: &str, exclude: &str) -> Result<Override, String> {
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
    globs.build().map_err(|e| e.to_string())
}

/// Whether an exclude glob of `globs` matches `path` or a folder it is in, below `root`, as
/// excluding a folder excludes what it holds. `is_dir` is `path`'s own kind.
pub fn excluded(globs: &Override, root: &Path, path: &Path, is_dir: bool) -> bool {
    path.ancestors()
        .take_while(|a| *a != root && a.starts_with(root))
        .enumerate()
        .any(|(i, a)| globs.matched(a, is_dir || i > 0).is_ignore())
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
pub fn ending_with<'a>(entries: &'a [Box<Entry>], tail: &str) -> Vec<&'a Entry> {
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
        .map(|e| &**e)
        .filter(|e| {
            let rel = norm(&e.rel);
            rel == tail || rel.ends_with(&inner)
        })
        .collect()
}

type Walk = Receiver<Vec<Box<Entry>>>;

fn build(root: &Path, exclude: &str, seen: &AtomicUsize) -> Vec<Box<Entry>> {
    let Ok(w) = walker(root, "", exclude) else {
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
    // Boxed in order, so Go to file's pass over them reads memory in order.
    out.into_iter().map(Box::new).collect()
}

/// The files of the open folder, walked on a background thread once the folder's
/// `[files] exclude` is known ([`FileIndex::set_exclude`]) and kept current from watcher
/// events, which the watcher has already sorted by the ignore rules (`files::Rules`). Entries
/// stay sorted by `rel`, so each changed path costs a binary search; a batch that removes or
/// adds any costs one pass over the entries, boxed so that pass moves a pointer each (user
/// study item B5).
pub struct FileIndex {
    root: PathBuf,
    entries: Vec<Box<Entry>>,
    /// A walk's result to come, and how many files it has seen.
    building: Option<(Walk, Arc<AtomicUsize>)>,
    /// `[files] exclude`, which the walk leaves out.
    exclude: String,
    /// A listed path changed while a walk ran: walk again once it lands.
    stale: bool,
    /// Changes whenever `entries` does, so cached rankings know to redo.
    pub generation: u64,
}

impl FileIndex {
    /// An empty index; [`FileIndex::set_exclude`] starts the first walk.
    pub fn new(root: PathBuf) -> Self {
        FileIndex {
            root,
            entries: Vec::new(),
            building: None,
            exclude: String::new(),
            stale: false,
            generation: 0,
        }
    }

    /// Walks the folder again, leaving out `exclude` (comma-separated globs).
    pub fn set_exclude(&mut self, exclude: &str, ctx: &egui::Context) {
        exclude.clone_into(&mut self.exclude);
        self.rebuild(ctx);
    }

    fn rebuild(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let seen = Arc::new(AtomicUsize::new(0));
        let (root, counter, ctx) = (self.root.clone(), seen.clone(), ctx.clone());
        let exclude = self.exclude.clone();
        std::thread::spawn(move || {
            let _ = tx.send(build(&root, &exclude, &counter));
            ctx.request_repaint();
        });
        self.building = Some((rx, seen));
        self.stale = false;
    }

    /// Takes a finished walk, and starts another if the folder changed meanwhile. Call once
    /// per frame.
    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some((rx, _)) = &self.building
            && let Ok(entries) = rx.try_recv()
        {
            self.entries = entries;
            self.building = None;
            self.generation += 1;
            if self.stale {
                self.rebuild(ctx);
            }
        }
    }

    /// While a walk runs: the files seen so far.
    pub fn building(&self) -> Option<usize> {
        self.building
            .as_ref()
            .map(|(_, n)| n.load(Ordering::Relaxed))
    }

    pub fn entries(&self) -> &[Box<Entry>] {
        &self.entries
    }

    /// The watcher saw these paths change. Only [`Class::Listed`] ones concern the index: a
    /// new file goes in, a removed file or folder comes out with what it held. A changed
    /// ignore file, or a new folder with nothing listed under it (one moved in), walks again.
    pub fn on_changed(&mut self, changes: &[Change], ctx: &egui::Context) {
        let rules_file = |c: &Change| {
            c.path
                .file_name()
                .is_some_and(|n| n == ".gitignore" || n == ".ignore")
                || c.path.strip_prefix(&self.root).ok() == Some(Path::new(".git/info/exclude"))
        };
        if self.building.is_some() {
            // The walk may have passed them already.
            self.stale |= changes
                .iter()
                .any(|c| c.class == Class::Listed || rules_file(c));
            return;
        }
        // Applied in order, so a path's last change wins, whatever came before it in the
        // batch: a staged save's temp file made and renamed away stays out, and a file
        // removed and written again stays in. `added` holds new entries by `rel`, so a later
        // removal takes them out again; `doomed` marks old entries, so a later write keeps one.
        let mut doomed: Vec<bool> = Vec::new();
        let mut added: BTreeMap<String, Box<Entry>> = BTreeMap::new();
        for c in changes {
            if rules_file(c) {
                self.rebuild(ctx);
                return;
            }
            if c.class != Class::Listed {
                continue;
            }
            let Ok(rel) = c.path.strip_prefix(&self.root) else {
                continue;
            };
            // With the separators the walk's paths have, as `rel` is compared as text.
            let rel_path: PathBuf = rel.iter().collect();
            let rel = rel_path.to_string_lossy();
            let at = self.entries.binary_search_by(|e| e.rel.as_str().cmp(&rel));
            match c.kind {
                Kind::File => match at {
                    Ok(i) => {
                        if let Some(d) = doomed.get_mut(i) {
                            *d = false;
                        }
                    }
                    Err(_) => {
                        if let Some(e) = Entry::new(&self.root, self.root.join(&rel_path)) {
                            added.insert(e.rel.clone(), Box::new(e));
                        }
                    }
                },
                Kind::Folder => {
                    // Nothing listed under it, or what was is going: walk to see what it holds.
                    let under = self.under(&rel);
                    if under.is_empty() || doomed.get(under).is_some_and(|d| d.contains(&true)) {
                        self.rebuild(ctx);
                        return;
                    }
                }
                Kind::Gone => {
                    let mut under = self.under(&rel);
                    if let Ok(i) = at {
                        under = i..i + 1;
                    }
                    if !under.is_empty() {
                        if doomed.is_empty() {
                            doomed = vec![false; self.entries.len()];
                        }
                        doomed[under].fill(true);
                    }
                    if added.remove(&*rel).is_none() && !added.is_empty() {
                        let prefix = format!("{rel}{}", std::path::MAIN_SEPARATOR);
                        let inside: Vec<String> = added
                            .range(prefix.clone()..)
                            .take_while(|(k, _)| k.starts_with(&prefix))
                            .map(|(k, _)| k.clone())
                            .collect();
                        for k in inside {
                            added.remove(&k);
                        }
                    }
                }
            }
        }
        if added.is_empty() && !doomed.contains(&true) {
            return;
        }
        if doomed.is_empty() {
            doomed = vec![false; self.entries.len()];
        }
        // Where each new entry goes among the entries as they are: one pass then takes the
        // removals out and puts these in, with no string compared. `added` is in order.
        let added: Vec<(usize, Box<Entry>)> = added
            .into_values()
            .map(|e| (self.entries.partition_point(|x| x.rel < e.rel), e))
            .collect();
        let old = std::mem::take(&mut self.entries);
        self.entries.reserve(old.len() + added.len());
        let mut added = added.into_iter().peekable();
        for (i, (e, doomed)) in old.into_iter().zip(doomed).enumerate() {
            while let Some((_, a)) = added.next_if(|(at, _)| *at <= i) {
                self.entries.push(a);
            }
            if !doomed {
                self.entries.push(e);
            }
        }
        self.entries.extend(added.map(|(_, a)| a));
        self.generation += 1;
    }

    /// The entries inside the folder `rel`: one run, since they sort together.
    fn under(&self, rel: &str) -> Range<usize> {
        let prefix = format!("{rel}{}", std::path::MAIN_SEPARATOR);
        let lo = self.entries.partition_point(|e| e.rel < prefix);
        let n = self.entries[lo..].partition_point(|e| e.rel.starts_with(&prefix));
        lo..lo + n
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
pub fn rank(entries: &[Box<Entry>], query: &str, limit: usize) -> Vec<(usize, Vec<usize>)> {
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

    /// Boxed after they are all made, as `build` does.
    fn entries(root: &Path, rels: &[&str]) -> Vec<Box<Entry>> {
        let made: Vec<Entry> = rels
            .iter()
            .filter_map(|r| Entry::new(root, root.join(r)))
            .collect();
        made.into_iter().map(Box::new).collect()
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

    /// User study item B5: a burst of 100,000 watcher changes (half under an ignored
    /// `node_modules`, the rest edits, new files and removals of indexed files) reaching the
    /// UI thread with 250,000 files in Go to file and 40 open tabs. Prints the UI thread's time
    /// per frame, the watcher thread's time to sort the burst, and the old UI-thread path
    /// (copied below) on the first 400 changes; it took a whole burst in one frame.
    /// `cargo test --release -p atomacode bench_watcher_burst -- --ignored --nocapture
    /// --test-threads=1`
    #[test]
    #[ignore]
    fn bench_watcher_burst_250k_index() {
        use crate::files::{CHANGES_PER_FRAME, Rules};
        use std::hint::black_box;
        let d = std::env::temp_dir().join(format!("atomacode-burst-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("open")).unwrap();
        fs::write(d.join(".gitignore"), "node_modules/\n").unwrap();
        let ctx = egui::Context::default();
        let rel = |i: usize| {
            format!(
                "packages/pkg-{:03}/src/m{}/file{i}.ts",
                i / 1000,
                i / 100 % 10
            )
        };
        let mut index = FileIndex::new(d.clone());
        index.entries = (0..250_000)
            .filter_map(|i| Entry::new(&d, d.join(rel(i))).map(Box::new))
            .collect();
        index.entries.sort_by(|a, b| a.rel.cmp(&b.rel));
        let mut editors = crate::editor::Editors::new();
        for i in 0..40 {
            let p = d.join("open").join(format!("t{i}.ts"));
            fs::write(&p, "x").unwrap();
            editors.open(&p).unwrap();
        }
        let mut tree = crate::files::FileTree::new(d.clone());
        let mut search = crate::search::SearchView::default();
        let change = |path: PathBuf, kind, class| Change { path, kind, class };
        let changes: Vec<Change> = (0..100_000)
            .map(|i| match i % 10 {
                0..=4 => change(
                    d.join(format!("node_modules/.pnpm/p{}/index{i}.js", i / 50)),
                    Kind::File,
                    Class::Ignored,
                ),
                5..=7 => change(d.join(rel(i * 2 % 250_000)), Kind::File, Class::Listed),
                8 => change(
                    d.join(format!("packages/new/f{i}.ts")),
                    Kind::File,
                    Class::Listed,
                ),
                _ => change(d.join(rel(i * 7 % 250_000)), Kind::Gone, Class::Listed),
            })
            .collect();
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;

        // The watcher's thread: a stat and the rules for each path, node_modules sorted by
        // .gitignore (no watcher_exclude), then dropped by the default watcher_exclude.
        for unwatched in ["", crate::settings::WATCHER_EXCLUDE] {
            let mut rules = Rules::new(&d, "**/.git", unwatched).unwrap();
            let t = Instant::now();
            for c in &changes {
                black_box(crate::files::sort_path(Some(&mut rules), c.path.clone()));
            }
            println!(
                "watcher thread, watcher_exclude {unwatched:?}: {:.0} ms for 100,000 paths",
                ms(t)
            );
        }

        // The UI thread now: at most CHANGES_PER_FRAME a frame, as `App::poll_watcher` takes
        // them (the language servers, git and Instances are left out: no server runs here,
        // git only notes the time, Instances compares two paths).
        let (tx, rx) = channel();
        for c in changes.iter().cloned() {
            tx.send(c).unwrap();
        }
        let mut frames = Vec::new();
        let mut in_index = 0.0;
        loop {
            let t = Instant::now();
            let batch: Vec<Change> = rx.try_iter().take(CHANGES_PER_FRAME).collect();
            if batch.is_empty() {
                break;
            }
            let i = Instant::now();
            index.on_changed(&batch, &ctx);
            in_index += ms(i);
            let paths: Vec<PathBuf> = batch.into_iter().map(|c| c.path).collect();
            tree.on_changed(&paths);
            search.on_changed(&paths);
            black_box(editors.on_disk_changed(&paths));
            frames.push(ms(t));
        }
        let total: f64 = frames.iter().sum();
        let mut sorted = frames.clone();
        sorted.sort_by(f64::total_cmp);
        println!(
            "UI thread now: {} frames of {CHANGES_PER_FRAME}, median {:.2} ms, max {:.2} ms, \
             total {total:.0} ms ({in_index:.0} ms in the index); {} files in the index after",
            frames.len(),
            sorted[sorted.len() / 2],
            sorted[sorted.len() - 1],
            index.entries.len()
        );
        assert!(index.building().is_none(), "no walk");

        // Before: the old UI-thread path (Watcher::drain, FileIndex::on_changed and
        // Editors::on_disk_changed as they were), on the first 400 changes, with their
        // files on disk as the stats need. It took a whole burst in one frame.
        let sample = &changes[..400];
        for c in sample.iter().filter(|c| c.kind == Kind::File) {
            fs::create_dir_all(c.path.parent().unwrap()).unwrap();
            fs::write(&c.path, "").unwrap();
        }
        let t = Instant::now();
        let mut paths: Vec<PathBuf> = sample.iter().map(|c| c.path.clone()).collect();
        paths.sort();
        paths.dedup();
        let entries = &mut index.entries;
        let mut new_file = false;
        for p in &paths {
            if p.exists() {
                new_file |= p.is_file() && !entries.iter().any(|e| &e.path == p);
            } else {
                entries.retain(|e| !e.path.starts_with(p));
            }
        }
        tree.on_changed(&paths);
        search.on_changed(&paths);
        black_box(
            editors
                .bufs
                .iter()
                .filter(|b| paths.contains(&b.path))
                .count(),
        );
        let before = ms(t);
        println!(
            "UI thread before: {before:.0} ms for 400 changes in one frame, so about {:.0} s \
             for the 100,000 (linear: each path scanned the whole index) [extrapolated]",
            before * 250.0 / 1000.0
        );
        black_box(new_file);
        let _ = fs::remove_dir_all(&d);
        assert!(sorted[sorted.len() - 1] < 8.0, "half a frame at 60 Hz");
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
        let entries: Vec<Box<Entry>> = [
            "src/main.rs",
            "crates/app/src/main.rs",
            "crates/app/src/lib.rs",
            "crates/app/src/domain.rs",
        ]
        .iter()
        .map(|r| Box::new(Entry::new(root, root.join(r)).unwrap()))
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

    /// One UI batch can hold the same path twice (from several watcher batches): the last
    /// change wins, also across a folder and what it holds (B5 review).
    #[test]
    fn a_paths_last_change_in_a_batch_wins() {
        let root = Path::new("/p");
        let sep = |r: &str| r.replace('/', std::path::MAIN_SEPARATOR_STR);
        let ctx = egui::Context::default();
        let mut index = FileIndex::new(root.to_path_buf());
        let rels: Vec<String> = ["a.luau", "src/b.luau", "src/c.luau", "y.luau"]
            .iter()
            .map(|r| sep(r))
            .collect();
        index.entries = entries(root, &rels.iter().map(String::as_str).collect::<Vec<_>>());
        let ch = |rel: &str, kind| Change {
            path: root.join(sep(rel)),
            kind,
            class: Class::Listed,
        };
        let listed = |index: &FileIndex| -> Vec<String> {
            index
                .entries()
                .iter()
                .map(|e| e.rel.replace('\\', "/"))
                .collect()
        };
        use Kind::*;
        // A staged save: the temp file is made, then renamed over the target.
        let tmp = ".y.luau.atomacode-tmp";
        index.on_changed(&[ch(tmp, File), ch(tmp, Gone), ch("y.luau", File)], &ctx);
        assert_eq!(
            listed(&index),
            ["a.luau", "src/b.luau", "src/c.luau", "y.luau"]
        );
        // Renamed away and written again: still there.
        index.on_changed(&[ch("y.luau", Gone), ch("y.luau", File)], &ctx);
        assert_eq!(listed(&index).len(), 4);
        // A new file in a folder that then goes, and a folder that goes with one file written
        // back into it.
        index.on_changed(
            &[
                ch("src/new.luau", File),
                ch("src", Gone),
                ch("src/b.luau", File),
                ch("z.luau", File),
                ch("z.luau", Gone),
                ch("z.luau", File),
            ],
            &ctx,
        );
        assert_eq!(listed(&index), ["a.luau", "src/b.luau", "y.luau", "z.luau"]);
        assert!(index.building().is_none(), "no walk");
        // A folder that went and came back in one batch: walked, as what it holds is unknown.
        index.on_changed(&[ch("src", Gone), ch("src", Folder)], &ctx);
        assert!(index.building().is_some());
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
        fs::write(d.join("secret.env"), "").unwrap();
        let ctx = egui::Context::default();
        let mut index = FileIndex::new(d.clone());
        let wait = |index: &mut FileIndex| {
            let t = Instant::now();
            while index.building().is_some() && t.elapsed() < Duration::from_secs(10) {
                index.poll(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        index.set_exclude("*.env", &ctx);
        wait(&mut index);
        let rels = |index: &FileIndex| -> Vec<String> {
            index
                .entries()
                .iter()
                .map(|e| e.rel.replace('\\', "/"))
                .collect()
        };
        assert_eq!(rels(&index), [".gitignore", ".hidden.toml", "src/a.luau"]);
        let change = |rel: &str, kind: Kind| Change {
            path: d.join(rel),
            kind,
            class: Class::Listed,
        };
        let g = index.generation;
        index.on_changed(&[change("src/a.luau", Kind::Gone)], &ctx);
        assert!(index.generation > g && !rels(&index).contains(&"src/a.luau".into()));
        // A new file goes in at once, in order, with no walk.
        index.on_changed(&[change("src/b.luau", Kind::File)], &ctx);
        assert!(index.building().is_none());
        assert_eq!(rels(&index), [".gitignore", ".hidden.toml", "src/b.luau"]);
        // Paths the watcher found ignored or hidden stay out.
        let ignored = Change {
            class: Class::Ignored,
            ..change("out/new.luau", Kind::File)
        };
        index.on_changed(&[ignored], &ctx);
        assert_eq!(rels(&index).len(), 3);
        // A removed folder takes its files, not those of a folder whose name starts alike.
        index.on_changed(
            &[
                change("src/c.luau", Kind::File),
                change("src2/d.luau", Kind::File),
                change("src 3.luau", Kind::File),
            ],
            &ctx,
        );
        index.on_changed(&[change("src", Kind::Gone)], &ctx);
        assert_eq!(
            rels(&index),
            [".gitignore", ".hidden.toml", "src 3.luau", "src2/d.luau"]
        );
        // A folder moved in with nothing listed under it walks again.
        fs::create_dir_all(d.join("moved")).unwrap();
        fs::write(d.join("moved/e.luau"), "").unwrap();
        index.on_changed(&[change("moved", Kind::Folder)], &ctx);
        wait(&mut index);
        assert!(rels(&index).contains(&"moved/e.luau".into()));
        // So does a changed ignore file; a change during the walk walks once more after it.
        fs::write(d.join(".gitignore"), "out/\nmoved/\n").unwrap();
        index.on_changed(&[change(".gitignore", Kind::File)], &ctx);
        assert!(index.building().is_some());
        index.on_changed(&[change("late.luau", Kind::File)], &ctx);
        assert!(index.stale);
        wait(&mut index);
        assert!(!index.stale && !rels(&index).contains(&"moved/e.luau".into()));
        let _ = fs::remove_dir_all(&d);
    }
}
