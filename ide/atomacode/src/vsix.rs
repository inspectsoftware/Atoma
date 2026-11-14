//! Installing an extension from a `.vsix` file (ADR 0020 decision 5).
//!
//! A `.vsix` is a zip from a stranger, so this module is a trust boundary. It writes only
//! the files under the archive's `extension/` folder, refuses a name that could leave the
//! target folder, and bounds how much it unpacks. Nothing is run. The zip reader is
//! AtomaCode's own, over `flate2`, which was already in the build.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Most files one archive may list.
const MAX_ENTRIES: usize = 20_000;
/// Most bytes one extension may unpack to.
const MAX_BYTES: u64 = 512 << 20;
/// Most bytes of the archive's file list, and of `package.json`.
const MAX_LIST: u64 = 32 << 20;
const MAX_MANIFEST: u64 = 4 << 20;
/// The archive folder that holds the extension.
const ROOT: &str = "extension/";

const END_RECORD: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
const LIST_ENTRY: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
const FILE_HEADER: [u8; 4] = [0x50, 0x4b, 0x03, 0x04];

/// One file in a zip's list (its central directory).
struct Entry {
    name: String,
    /// 0 stored, 8 deflate.
    method: u16,
    crc: u32,
    packed: u64,
    size: u64,
    /// Where its header starts.
    header: u64,
}

/// What `install` did.
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    /// `publisher.name`.
    pub id: String,
    pub version: String,
    pub dir: PathBuf,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The files a zip lists. Zip64 and encrypted archives are refused.
fn entries<R: Read + Seek>(zip: &mut R) -> Result<Vec<Entry>, String> {
    let broken = |what: &str| format!("it isn't a complete zip file ({what})");
    let io = |_| broken("it can't be read");
    let len = zip.seek(SeekFrom::End(0)).map_err(io)?;
    // The end record is the last 22 bytes, or sits before a comment of up to 65,535 bytes.
    let tail_len = len.min(22 + 65_535);
    let mut tail = vec![0; tail_len as usize];
    zip.seek(SeekFrom::Start(len - tail_len)).map_err(io)?;
    zip.read_exact(&mut tail).map_err(io)?;
    let end = tail
        .windows(22)
        .rposition(|w| w[..4] == END_RECORD)
        .ok_or_else(|| broken("no end record"))?;
    let end = &tail[end..];
    let count = u16_at(end, 10) as usize;
    let (list_len, list_at) = (u64::from(u32_at(end, 12)), u64::from(u32_at(end, 16)));
    if count == 0xFFFF || list_at == 0xFFFF_FFFF {
        return Err("it is too large (zip64 archives aren't supported)".to_owned());
    }
    if count > MAX_ENTRIES {
        return Err(format!("it lists more than {MAX_ENTRIES} files"));
    }
    if list_len > MAX_LIST || list_at + list_len > len {
        return Err(broken("its file list is cut off"));
    }
    let mut list = vec![0; list_len as usize];
    zip.seek(SeekFrom::Start(list_at)).map_err(io)?;
    zip.read_exact(&mut list).map_err(io)?;

    let mut found = Vec::with_capacity(count);
    let mut at = 0;
    for _ in 0..count {
        let h = list
            .get(at..at + 46)
            .filter(|h| h[..4] == LIST_ENTRY)
            .ok_or_else(|| broken("a damaged file entry"))?;
        let (name_len, extra, comment) = (
            u16_at(h, 28) as usize,
            u16_at(h, 30) as usize,
            u16_at(h, 32) as usize,
        );
        let name = list
            .get(at + 46..at + 46 + name_len)
            .ok_or_else(|| broken("a cut-off file name"))?;
        let name = String::from_utf8(name.to_vec())
            .map_err(|_| "a file name in it isn't UTF-8".to_owned())?;
        let e = Entry {
            name,
            method: u16_at(h, 10),
            crc: u32_at(h, 16),
            packed: u64::from(u32_at(h, 20)),
            size: u64::from(u32_at(h, 24)),
            header: u64::from(u32_at(h, 42)),
        };
        if u16_at(h, 8) & 1 != 0 {
            return Err("it is encrypted".to_owned());
        }
        if [e.packed, e.size, e.header].contains(&0xFFFF_FFFF) {
            return Err("it is too large (zip64 archives aren't supported)".to_owned());
        }
        found.push(e);
        at += 46 + name_len + extra + comment;
    }
    Ok(found)
}

/// Writes one file's content to `out`. It stops at the length the list gave, and checks the
/// CRC: a file that unpacks to more than it declared is an error, not a full disk.
fn extract<R: Read + Seek>(zip: &mut R, e: &Entry, out: &mut impl Write) -> Result<(), String> {
    let bad = |what: &str| format!("{}: {what}", e.name);
    let mut h = [0u8; 30];
    zip.seek(SeekFrom::Start(e.header))
        .and_then(|_| zip.read_exact(&mut h))
        .map_err(|_| bad("its data is cut off"))?;
    if h[..4] != FILE_HEADER {
        return Err(bad("its header is damaged"));
    }
    let skip = i64::from(u16_at(&h, 26)) + i64::from(u16_at(&h, 28));
    zip.seek(SeekFrom::Current(skip))
        .map_err(|_| bad("its data is cut off"))?;
    let packed = zip.by_ref().take(e.packed);
    let mut data: Box<dyn Read + '_> = match e.method {
        0 => Box::new(packed),
        8 => Box::new(flate2::read::DeflateDecoder::new(packed)),
        m => return Err(bad(&format!("compression method {m} isn't supported"))),
    };
    let mut crc = flate2::Crc::new();
    let mut left = e.size;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = data
            .read(&mut buf)
            .map_err(|_| bad("its data is damaged"))?;
        if n == 0 {
            break;
        }
        if n as u64 > left {
            return Err(bad("it unpacks to more than the archive says"));
        }
        left -= n as u64;
        crc.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|err| bad(&format!("couldn't write it: {err}")))?;
    }
    if left != 0 || crc.sum() != e.crc {
        return Err(bad("its data is damaged"));
    }
    Ok(())
}

/// Where a zip entry goes under the extension's folder. `None` for a folder, and for an
/// entry outside `extension/`: those are not written. A name that could leave the folder
/// fails the whole install.
fn target(name: &str) -> Result<Option<&str>, String> {
    let Some(rel) = name.strip_prefix(ROOT) else {
        return Ok(None);
    };
    if rel.is_empty() || rel.ends_with('/') {
        return Ok(None);
    }
    let safe = rel.split('/').all(|part| {
        !matches!(part, "" | "." | "..")
            && !part.contains(|c: char| c == '\\' || c == ':' || c.is_control())
    });
    if safe {
        Ok(Some(rel))
    } else {
        Err(format!("it holds a file with an unsafe name: {name:?}"))
    }
}

/// Installs the extension in the `.vsix` file into `dir`, the extensions folder, in place
/// of any other version of it. A failed install leaves `dir` as it was.
pub fn install(vsix: &Path, dir: &Path) -> Result<Installed, String> {
    let mut zip = File::open(vsix).map_err(|e| format!("it can't be opened: {e}"))?;
    install_from(&mut zip, dir)
}

fn install_from<R: Read + Seek>(zip: &mut R, dir: &Path) -> Result<Installed, String> {
    let all = entries(zip)?;
    let mut files = Vec::new();
    let mut total = 0u64;
    for e in &all {
        if let Some(rel) = target(&e.name)? {
            total += e.size;
            files.push((e, rel));
        }
    }
    if total > MAX_BYTES {
        return Err(format!("it unpacks to more than {} MB", MAX_BYTES >> 20));
    }
    let (manifest, _) = files
        .iter()
        .find(|(_, rel)| *rel == "package.json")
        .ok_or("it has no extension/package.json: it isn't a VS Code extension")?;
    if manifest.size > MAX_MANIFEST {
        return Err("its package.json is too large".to_owned());
    }
    let mut json = Vec::new();
    extract(zip, manifest, &mut json)?;
    let (id, version) = crate::ext::identity(&String::from_utf8_lossy(&json))?;

    fs::create_dir_all(dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    // A name `ext::scan` skips, so a half-unpacked extension is never loaded.
    let temp = dir.join(format!(".installing-{id}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&temp);
    let placed = unpack(zip, &files, &temp).and_then(|()| {
        // One version per extension: other folders with this id go first.
        let (installed, _) = crate::ext::scan(dir);
        for old in installed.iter().filter(|x| x.id.eq_ignore_ascii_case(&id)) {
            fs::remove_dir_all(&old.dir)
                .map_err(|e| format!("couldn't remove version {}: {e}", old.version))?;
        }
        let to = dir.join(format!("{id}-{version}"));
        // A broken folder of that name, which `scan` didn't list.
        let _ = fs::remove_dir_all(&to);
        fs::rename(&temp, &to).map_err(|e| format!("couldn't put it in place: {e}"))?;
        Ok(to)
    });
    match placed {
        Ok(dir) => Ok(Installed { id, version, dir }),
        Err(e) => {
            let _ = fs::remove_dir_all(&temp);
            Err(e)
        }
    }
}

fn unpack<R: Read + Seek>(zip: &mut R, files: &[(&Entry, &str)], to: &Path) -> Result<(), String> {
    for (e, rel) in files {
        let path = to.join(rel);
        let made = path.parent().map_or(Ok(()), fs::create_dir_all);
        let mut file = made
            .and_then(|()| File::create(&path))
            .map_err(|err| format!("{}: couldn't create it: {err}", e.name))?;
        extract(zip, e, &mut file)?;
    }
    Ok(())
}

/// Removes an installed extension: `folder` must be directly inside `dir`, the extensions
/// folder.
pub fn uninstall(dir: &Path, folder: &Path) -> Result<(), String> {
    if folder.parent() != Some(dir) {
        return Err("it isn't in the extensions folder".to_owned());
    }
    fs::remove_dir_all(folder).map_err(|e| format!("couldn't remove it: {e}"))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::ext::tests::{GRAMMAR, Temp};
    use std::io::Cursor;

    /// A zip of (name, content, deflated?) files, built by hand so tests can also build
    /// archives no zip tool would write.
    pub fn zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let (mut out, mut list) = (Vec::new(), Vec::new());
        for (name, data, deflate) in files {
            let packed = if *deflate {
                let mut e =
                    flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                e.write_all(data).unwrap();
                e.finish().unwrap()
            } else {
                data.to_vec()
            };
            let mut crc = flate2::Crc::new();
            crc.update(data);
            let method: u16 = if *deflate { 8 } else { 0 };
            let header = out.len() as u32;
            let sizes = [crc.sum(), packed.len() as u32, data.len() as u32];
            let common = |to: &mut Vec<u8>| {
                to.extend(20u16.to_le_bytes()); // version needed
                to.extend(0u16.to_le_bytes()); // flags
                to.extend(method.to_le_bytes());
                to.extend([0; 4]); // time and date
                to.extend(sizes.iter().flat_map(|v| v.to_le_bytes()));
                to.extend((name.len() as u16).to_le_bytes());
            };
            out.extend(FILE_HEADER);
            common(&mut out);
            out.extend(0u16.to_le_bytes()); // extra length
            out.extend(name.as_bytes());
            out.extend(&packed);
            list.extend(LIST_ENTRY);
            list.extend(20u16.to_le_bytes()); // version made by
            common(&mut list);
            list.extend([0; 12]); // extra and comment lengths, disk, attributes
            list.extend(header.to_le_bytes());
            list.extend(name.as_bytes());
        }
        let list_at = out.len() as u32;
        out.extend(&list);
        out.extend(END_RECORD);
        out.extend([0; 4]); // disk numbers
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((files.len() as u16).to_le_bytes());
        out.extend((list.len() as u32).to_le_bytes());
        out.extend(list_at.to_le_bytes());
        out.extend(0u16.to_le_bytes()); // comment length
        out
    }

    pub fn manifest(version: &str) -> String {
        format!(
            r#"{{ "name": "toy", "publisher": "acme", "version": "{version}", "contributes": {{
                "languages": [{{ "id": "toy", "extensions": [".toy"] }}],
                "grammars": [{{ "language": "toy", "scopeName": "source.toy", "path": "./syntaxes/toy.json" }}] }} }}"#
        )
    }

    /// The toy extension as a `.vsix`, as a real one is laid out.
    pub fn toy_vsix(version: &str) -> Vec<u8> {
        let m = manifest(version);
        zip(&[
            ("extension.vsixmanifest", b"<PackageManifest/>", true),
            ("[Content_Types].xml", b"<Types/>", false),
            ("extension/", b"", false),
            ("extension/package.json", m.as_bytes(), true),
            ("extension/syntaxes/", b"", false),
            ("extension/syntaxes/toy.json", GRAMMAR.as_bytes(), true),
            ("extension/README.md", b"# Toy\n", false),
        ])
    }

    fn try_install(bytes: Vec<u8>, dir: &Path) -> Result<Installed, String> {
        install_from(&mut Cursor::new(bytes), dir)
    }

    /// The folder names in `dir`.
    fn folders(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .map(|d| {
                d.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    #[test]
    fn installs_an_extension_and_replaces_its_older_version() {
        let t = Temp::new("vsix");
        let dir = t.0.join("extensions");
        let got = try_install(toy_vsix("1.0.0"), &dir).unwrap();
        assert_eq!(
            (got.id.as_str(), got.version.as_str()),
            ("acme.toy", "1.0.0")
        );
        assert_eq!(got.dir, dir.join("acme.toy-1.0.0"));
        assert_eq!(
            fs::read_to_string(got.dir.join("syntaxes/toy.json")).unwrap(),
            GRAMMAR
        );
        assert_eq!(fs::read(got.dir.join("README.md")).unwrap(), b"# Toy\n");
        // Only what is under `extension/` is written.
        assert_eq!(folders(&got.dir), ["README.md", "package.json", "syntaxes"]);
        let (found, problems) = crate::ext::scan(&dir);
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(found[0].grammars[0].scope, "source.toy");

        let got = try_install(toy_vsix("2.0.0"), &dir).unwrap();
        assert_eq!(got.version, "2.0.0");
        assert_eq!(
            folders(&dir),
            ["acme.toy-2.0.0"],
            "one version per extension"
        );
        // The same version again replaces itself.
        try_install(toy_vsix("2.0.0"), &dir).unwrap();
        assert_eq!(folders(&dir), ["acme.toy-2.0.0"]);

        assert!(
            uninstall(&dir, &t.0).is_err(),
            "not a folder of the extensions folder"
        );
        uninstall(&dir, &got.dir).unwrap();
        assert!(folders(&dir).is_empty());
    }

    /// Real archives, which are not in the repository: set `ATOMACODE_TEST_VSIX` to a folder
    /// of `.vsix` files. Each must install, load, and give grammars that the engine accepts.
    #[test]
    #[ignore = "needs real .vsix files: set ATOMACODE_TEST_VSIX"]
    fn installs_real_vsix_files() {
        let Some(from) = std::env::var_os("ATOMACODE_TEST_VSIX") else {
            println!("skipped: set ATOMACODE_TEST_VSIX");
            return;
        };
        let t = Temp::new("vsix-real");
        let mut count = 0;
        for f in fs::read_dir(from).unwrap().flatten().map(|e| e.path()) {
            if f.extension().is_some_and(|x| x == "vsix") {
                let got = install(&f, &t.0).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
                println!("  {} {}", got.id, got.version);
                count += 1;
            }
        }
        let (found, problems) = crate::ext::scan(&t.0);
        let (grammars, more) = crate::grammar::Grammars::new(&found, None);
        for p in problems.iter().chain(&more) {
            println!("  problem: {p}");
        }
        assert_eq!(found.len(), count, "every archive is an extension");
        assert!(problems.is_empty(), "{problems:#?}");
        // Every language with a grammar gives a lexer that takes a line.
        let mut lexers = 0;
        for l in found.iter().flat_map(|e| &e.languages) {
            let Some(ending) = l.extensions.first() else {
                continue;
            };
            let file = PathBuf::from(format!("x{ending}"));
            if let Some(mut lexer) = grammars.language(&file).and_then(|l| grammars.lexer(l)) {
                let state = lexer.initial();
                lexer.line("let x = \"s\"; // 1", &state, true, &mut Vec::new());
                lexers += 1;
            }
        }
        println!("  {count} extensions, {lexers} languages with a working grammar");
        // Their snippet files read, whatever comments they hold.
        let (snippets, problems) = crate::ext::snippets(&found);
        let mut endings: Vec<String> = snippets
            .iter()
            .map(|(ending, list)| format!("{ending}={}", list.len()))
            .collect();
        endings.sort();
        println!("  snippets by ending: {}", endings.join(" "));
        assert!(problems.is_empty(), "{problems:#?}");
        let matchers: usize = found.iter().map(|e| e.matchers.len()).sum();
        let themes: usize = found.iter().map(|e| e.themes.len()).sum();
        println!("  {matchers} problem matchers, {themes} themes");
        assert!(grammars.take_problems().is_empty());
        assert!(lexers > 0);
    }

    #[test]
    fn a_bad_archive_fails_and_leaves_nothing_behind() {
        let t = Temp::new("vsix-bad");
        let dir = t.0.join("extensions");
        try_install(toy_vsix("1.0.0"), &dir).unwrap();
        let m = manifest("9.0.0");
        let m = m.as_bytes();
        let with =
            |name: &'static str| zip(&[("extension/package.json", m, true), (name, b"x", false)]);
        let good = toy_vsix("9.0.0");

        let mut cut = good.clone();
        cut.truncate(good.len() - 30);
        // The first deflated byte of the last file's data: its CRC no longer matches.
        let mut damaged = zip(&[
            ("extension/package.json", m, true),
            ("extension/a.txt", b"hello hello", false),
        ]);
        let at = damaged
            .windows(11)
            .position(|w| w == b"hello hello")
            .unwrap();
        damaged[at] = b'j';
        // A list that says the file is one byte shorter than it unpacks to.
        let mut lying = zip(&[("extension/package.json", m, false)]);
        let list = lying.windows(4).position(|w| w == LIST_ENTRY).unwrap();
        lying[list + 24..list + 28].copy_from_slice(&(m.len() as u32 - 1).to_le_bytes());
        // A list that declares more than the limit.
        let mut huge = zip(&[
            ("extension/package.json", m, false),
            ("extension/big.bin", b"x", false),
        ]);
        let list = huge.windows(4).rposition(|w| w == LIST_ENTRY).unwrap();
        huge[list + 24..list + 28].copy_from_slice(&0xF000_0000u32.to_le_bytes());
        let many: Vec<(String, &[u8], bool)> = (0..=MAX_ENTRIES)
            .map(|i| (format!("extension/f{i}"), &b""[..], false))
            .collect();
        let many: Vec<(&str, &[u8], bool)> =
            many.iter().map(|(n, d, z)| (n.as_str(), *d, *z)).collect();

        let cases: Vec<(&str, Vec<u8>, &str)> = vec![
            (
                "not a zip",
                b"hello, this is not an archive at all".to_vec(),
                "isn't a complete zip file",
            ),
            ("empty", Vec::new(), "isn't a complete zip file"),
            ("cut off", cut, "isn't a complete zip file"),
            ("damaged", damaged, "its data is damaged"),
            ("lying", lying, "unpacks to more than the archive says"),
            ("huge", huge, "unpacks to more than 512 MB"),
            ("too many", zip(&many), "lists more than 20000 files"),
            ("dot dot", with("extension/../../evil.txt"), "unsafe name"),
            ("backslash", with("extension/..\\evil.txt"), "unsafe name"),
            ("drive", with("extension/C:/evil.txt"), "unsafe name"),
            ("stream", with("extension/a.txt:hidden"), "unsafe name"),
            ("empty part", with("extension//evil.txt"), "unsafe name"),
            (
                "no manifest",
                zip(&[("extension/readme.md", b"x", false)]),
                "no extension/package.json",
            ),
            (
                "bad id",
                zip(&[(
                    "extension/package.json",
                    br#"{"name":"..","publisher":"x","version":"1"}"#,
                    false,
                )]),
                "name",
            ),
            (
                "bad version",
                zip(&[(
                    "extension/package.json",
                    br#"{"name":"a","publisher":"x","version":"1/../2"}"#,
                    false,
                )]),
                "version",
            ),
        ];
        for (what, bytes, expected) in cases {
            let err = try_install(bytes, &dir).expect_err(what);
            assert!(err.contains(expected), "{what}: {err}");
            assert_eq!(
                folders(&dir),
                ["acme.toy-1.0.0"],
                "{what}: the folder is as it was"
            );
        }
        // An entry outside `extension/` is not an error: it is not written.
        let outside = zip(&[
            ("extension/package.json", m, true),
            ("../evil.txt", b"x", false),
            ("/abs.txt", b"x", false),
        ]);
        try_install(outside, &dir).unwrap();
        assert_eq!(folders(&dir), ["acme.toy-9.0.0"]);
        assert_eq!(
            folders(&t.0),
            ["extensions"],
            "nothing landed next to the extensions folder"
        );
    }
}
