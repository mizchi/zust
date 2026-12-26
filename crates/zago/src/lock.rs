//! Cargo.lock (versions 1 to 4), and where the sources of locked packages are.

use crate::toml::{self, Value};
use std::path::{Path, PathBuf};

pub const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

#[derive(Clone, Debug, PartialEq)]
pub struct LockDep {
    pub name: String,
    pub version: Option<String>,
    pub source: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LockPkg {
    pub name: String,
    pub version: String,
    /// `None` for path packages (workspace members and path dependencies)
    pub source: Option<String>,
    pub checksum: Option<String>,
    pub deps: Vec<LockDep>,
}

#[derive(Clone, Debug, Default)]
pub struct Lock {
    pub version: i64,
    pub packages: Vec<LockPkg>,
}

pub fn read(path: &Path) -> Result<Lock, String> {
    let text = std::fs::read_to_string(crate::fresh::observe(path)).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn parse(text: &str) -> Result<Lock, String> {
    parse_table(&toml::parse(text)?)
}

fn parse_table(t: &toml::Table) -> Result<Lock, String> {
    let version = match t.get("version") {
        Some(Value::Integer(v)) => *v,
        _ => 1,
    };
    let mut packages = vec![];
    // (a version 1 lock keeps the root package in `[root]`)
    let root = t.get("root").into_iter();
    for p in root.chain(t.get("package").and_then(Value::as_array).unwrap_or(&[]).iter()) {
        let p = p.as_table().ok_or("`[[package]]` is not a table")?;
        let s = |k: &str| toml::get_str(p, &[k]).map(str::to_string);
        let deps = p
            .get("dependencies")
            .map(Value::str_list)
            .unwrap_or_default()
            .iter()
            .map(|d| {
                // (`name`, `name version`, `name version (source)`)
                let mut it = d.splitn(3, ' ');
                let name = it.next().unwrap_or_default().to_string();
                let version = it.next().map(str::to_string);
                let source = it.next().map(|s| s.trim_start_matches('(').trim_end_matches(')').to_string());
                LockDep { name, version, source }
            })
            .collect();
        packages.push(LockPkg {
            name: s("name").ok_or("a locked package without a name")?,
            version: s("version").ok_or("a locked package without a version")?,
            source: s("source"),
            checksum: s("checksum"),
            deps,
        });
    }
    Ok(Lock { version, packages })
}

impl Lock {
    /// The locked package a dependency entry names. An entry without a source that fits several names the path
    /// package among them, as cargo reads it: a path package's entry never names its source
    pub fn find(&self, d: &LockDep) -> Option<usize> {
        let fit: Vec<usize> = (0..self.packages.len())
            .filter(|&i| {
                let p = &self.packages[i];
                p.name == d.name && d.version.as_ref().is_none_or(|v| *v == p.version) && d.source.as_ref().is_none_or(|s| p.source.as_ref() == Some(s))
            })
            .collect();
        match fit[..] {
            [one] => Some(one),
            _ if d.source.is_none() => match fit.iter().filter(|&&i| self.packages[i].source.is_none()).collect::<Vec<_>>()[..] {
                [&one] => Some(one),
                _ => None,
            },
            _ => None,
        }
    }
}

/// A lock's text with dependency edges added (`(package, dependency)`, lock indices), as cargo writes them: each
/// package's `dependencies` sorted by name, version and source, and an entry naming the version where the lock has
/// two of the name, and the source where it has two of the name and version. The rest of the text is kept
pub fn with_deps(text: &str, lock: &Lock, added: &[(usize, usize)]) -> Result<String, String> {
    let (table, sections) = toml::parse_with_array_tables(text, "package")?;
    // The resolver's indices refer to the lock it read before building the graph.
    let current = parse_table(&table)?;
    if current.version != lock.version || current.packages != lock.packages {
        return Err("Cargo.lock changed while resolving dependencies; rerun zago".into());
    }
    // (version 1 keeps the root in `[root]` and the checksums in `[metadata]`, and names each entry's source;
    //  version 2 has no `version` key either, and is written as 3 is)
    let v1 = lock.version < 2 && text.lines().any(|line| matches!(line.trim(), "[root]" | "[metadata]"));
    if v1 || sections.len() != lock.packages.len() {
        return Err("Cargo.lock is in the old format (version 1): run `cargo update` or `cargo generate-lockfile`".into());
    }
    let entry = |li: usize| {
        let p = &lock.packages[li];
        let same: Vec<&LockPkg> = lock.packages.iter().filter(|q| q.name == p.name).collect();
        if same.len() == 1 {
            p.name.clone()
        } else if same.iter().filter(|q| q.version == p.version).count() == 1 || p.source.is_none() {
            format!("{} {}", p.name, p.version)
        } else {
            format!("{} {} ({})", p.name, p.version, p.source.as_deref().unwrap_or_default())
        }
    };
    let mut out = String::with_capacity(text.len() + 64);
    for (b, section) in sections.iter().enumerate() {
        if b == 0 {
            out.push_str(&text[..section.start]);
        }
        let end = sections.get(b + 1).map_or(text.len(), |next| next.start);
        // (an edge the package lists already, in whatever form its entry has, is not added again)
        let listed = |t: usize| lock.packages[b].deps.iter().any(|x| lock.find(x) == Some(t));
        let mut new: Vec<String> = added.iter().filter(|a| a.0 == b && !listed(a.1)).map(|a| entry(a.1)).collect();
        if new.is_empty() {
            out.push_str(&text[section.start..end]);
            continue;
        }
        let field = |name: &str| section.fields.iter().find(|(key, _)| key == name).map(|(_, range)| range);
        let append = section.fields.last().map_or(section.header_end, |(_, range)| range.end);
        let mut entries: Vec<String> = vec![];
        let (mut from, mut to) = (append, append);
        if let Some(dependencies) = field("dependencies") {
            // Reuse the parsed entries while replacing the complete assignment.
            entries = lock.packages[b].deps.iter().map(|x| {
                let mut e = x.name.clone();
                if let Some(v) = &x.version {
                    e += &format!(" {v}");
                }
                if let Some(s) = &x.source {
                    e += &format!(" ({s})");
                }
                e
            }).collect();
            (from, to) = (dependencies.start, dependencies.end);
        } else if let Some(replace) = field("replace") {
            (from, to) = (replace.start, replace.start);
        }
        new.retain(|n| !entries.contains(n));
        entries.extend(new);
        let key = |e: &String| {
            let mut it = e.splitn(3, ' ');
            (it.next().unwrap_or_default().to_string(), it.next().map(str::to_string), it.next().map(str::to_string))
        };
        entries.sort_by_key(key);
        entries.dedup();
        out.push_str(&text[section.start..from]);
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("dependencies = [\n");
        for e in &entries {
            out.push_str(&format!(" \"{e}\",\n"));
        }
        out.push_str("]\n");
        out.push_str(&text[to..end]);
    }
    if sections.is_empty() {
        out.push_str(text);
    }
    Ok(out)
}

pub fn cargo_home() -> PathBuf {
    match std::env::var_os("CARGO_HOME") {
        Some(h) => PathBuf::from(h),
        None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cargo"),
    }
}

/// crates.io's directories under `registry/index` and `registry/src`: cargo's own names for them (the sparse index
/// with the hash cargo uses since 1.85 and before; the git index). The name is the hash of the index's URL, so it is
/// the index's identity. Nothing inside a directory is trusted for this: another registry's `config.json` may name
/// crates.io as its `api` (a mirror does), and a directory of another name (`github.com-<hash>` of another
/// GitHub-hosted index) never counts, so a package of the same name and version from it is never taken for the
/// crates.io one. A cargo that hashes the URL another way gives a "not downloaded" error until its name is added here
const CRATES_IO_BUCKETS: [&str; 3] = ["github.com-1ecc6299db9ec823", "index.crates.io-1949cf8c6b5b557f", "index.crates.io-6f17d22bba15001f"];

/// The unpacked sources of a crates.io package (`$CARGO_HOME/registry/src/<index>/<name>-<version>`, where `cargo
/// fetch` and `cargo build` put them)
pub fn registry_dir(name: &str, version: &str) -> Option<PathBuf> {
    registry_dir_in(&cargo_home(), name, version)
}

pub fn registry_dir_in(home: &Path, name: &str, version: &str) -> Option<PathBuf> {
    CRATES_IO_BUCKETS
        .iter()
        .map(|b| home.join("registry/src").join(b).join(format!("{name}-{version}")))
        .find(|d| crate::fresh::is_file(&d.join("Cargo.toml")))
}

/// The registry index's entry for one version of a package, from cargo's cache of the sparse index
/// (`$CARGO_HOME/registry/index/<index>/.cache/<prefix>/<name>`: a header, then `version \0 json \0` pairs). cargo keeps
/// an entry for every package it resolved, also those it did not download (packages for other platforms)
pub fn index_entry(name: &str, version: &str) -> Option<crate::toml::Table> {
    index_entry_in(&cargo_home(), name, version)
}

pub fn index_entry_in(home: &Path, name: &str, version: &str) -> Option<crate::toml::Table> {
    let lower = name.to_lowercase();
    let prefix = match lower.len() {
        1 => "1".to_string(),
        2 => "2".to_string(),
        3 => format!("3/{}", &lower[..1]),
        _ => format!("{}/{}", &lower[..2], &lower[2..4]),
    };
    for b in CRATES_IO_BUCKETS {
        let Ok(bytes) = std::fs::read(crate::fresh::observe(home.join("registry/index").join(b).join(".cache").join(&prefix).join(&lower))) else { continue };
        let parts: Vec<&[u8]> = bytes.split(|&b| b == 0).collect();
        // (the header and the etag line come first; then the pairs)
        let mut i = 2;
        while i + 1 < parts.len() {
            if parts[i] == version.as_bytes() {
                let v = crate::json::parse(std::str::from_utf8(parts[i + 1]).ok()?).ok()?;
                return v.as_table().cloned();
            }
            i += 2;
        }
    }
    None
}

pub fn is_registry(source: &str) -> bool {
    source == CRATES_IO || source.starts_with("sparse+https://index.crates.io")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_deps_updates_formatted_lockfile_fields() {
        for dependencies in [
            "dependencies=[\"itoa\"]",
            "  dependencies = ['itoa'] # retained entries",
            "\n\"\\u0064ependencies\" = [\n 'itoa',\n\n] # multiline values",
        ] {
            let input = format!(
                "version = 4\n\n  [[ package ]] # package table\nname = \"app\"\nversion = \"0.1.0\"\n{dependencies}\n\n\
                 [package.details]\ndependencies = [\"other\"]\n\n\
                 [[package]]\nname = \"itoa\"\nversion = \"1.0.0\"\n\n\
                 [[package]]\nname = \"memchr\"\nversion = \"2.0.0\"\n"
            );
            let lock = parse(&input).unwrap();
            let updated = with_deps(&input, &lock, &[(0, 2)]).unwrap();
            let tail = input.find("[package.details]").unwrap();
            assert!(updated.ends_with(&input[tail..]), "{updated}");
            let updated = parse(&updated).unwrap();
            let deps: Vec<_> = updated.packages[0].deps.iter().map(|entry| entry.name.as_str()).collect();
            assert_eq!(deps, ["itoa", "memchr"]);
        }
    }

    #[test]
    fn with_deps_refuses_stale_package_indices() {
        let input = "version = 4\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n\
                     [[package]]\nname = \"itoa\"\nversion = \"1.0.0\"\n";
        let lock = parse(input).unwrap();
        let concurrent = input.replace("name = \"itoa\"", "name = \"memchr\"");
        let error = with_deps(&concurrent, &lock, &[(0, 1)]).unwrap_err();
        assert!(error.contains("Cargo.lock changed"), "{error}");
    }

    #[test]
    fn lockfile() {
        let l = parse(
            r#"
# This file is automatically @generated by Cargo.
version = 4

[[package]]
name = "app"
version = "0.1.0"
dependencies = [
 "rustc-hash 1.1.0",
 "rustc-hash 2.1.3",
 "fnv",
]

[[package]]
name = "fnv"
version = "1.0.7"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "3f9eec918d3f24069decb9af1554cad7c880e2da24a9afd88aca000531ab82c1"

[[package]]
name = "rustc-hash"
version = "1.1.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "rustc-hash"
version = "2.1.3"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#,
        )
        .unwrap();
        assert_eq!(l.version, 4);
        assert_eq!(l.packages.len(), 4);
        let app = &l.packages[0];
        assert_eq!(app.source, None);
        assert_eq!(app.deps[0], LockDep { name: "rustc-hash".into(), version: Some("1.1.0".into()), source: None });
        assert_eq!(l.find(&app.deps[1]), Some(3));
        assert_eq!(l.find(&app.deps[2]), Some(1));
        assert_eq!(l.find(&LockDep { name: "rustc-hash".into(), version: None, source: None }), None);
    }

    /// Another registry's directories are never taken for crates.io's, also when crates.io's copy is missing: one on
    /// the same host (`github.com-<other hash>`), and one whose `config.json` names crates.io as its `api`
    #[test]
    fn only_crates_io_directories() {
        let home = std::env::temp_dir().join(format!("zago-home-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&home);
        let put = |p: &str, text: &str| {
            let f = home.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        };
        let entry = |name: &str| format!("\u{3}\u{2}\0\0\0etag: x\x001.0.7\0{{\"name\":\"{name}\",\"vers\":\"1.0.7\",\"deps\":[]}}\0");
        // (another registry on github.com, with the package and its index entry)
        put("registry/index/github.com-0123456789abcdef/config.json", "{\"dl\":\"https://example.com/dl\",\"api\":\"https://example.com\"}");
        put("registry/index/github.com-0123456789abcdef/.cache/3/f/fnv", &entry("fnv"));
        put("registry/src/github.com-0123456789abcdef/fnv-1.0.7/Cargo.toml", "[package]\nname = \"fnv\"\nversion = \"1.0.7\"\n");
        assert_eq!(registry_dir_in(&home, "fnv", "1.0.7"), None);
        assert!(index_entry_in(&home, "fnv", "1.0.7").is_none());
        // (a registry whose config.json names crates.io's api, as a mirror's does)
        put("registry/index/index.crates.io-aaaaaaaaaaaaaaaa/config.json", "{\"dl\":\"https://example.com/crates\",\"api\":\"https://crates.io\"}");
        put("registry/index/index.crates.io-aaaaaaaaaaaaaaaa/.cache/3/f/fnv", &entry("fnv"));
        put("registry/src/index.crates.io-aaaaaaaaaaaaaaaa/fnv-1.0.7/Cargo.toml", "[package]\nname = \"fnv\"\nversion = \"1.0.7\"\n");
        assert_eq!(registry_dir_in(&home, "fnv", "1.0.7"), None);
        assert!(index_entry_in(&home, "fnv", "1.0.7").is_none());
        // (crates.io's sparse index under cargo's name)
        put("registry/index/index.crates.io-1949cf8c6b5b557f/.cache/3/f/fnv", &entry("fnv"));
        put("registry/src/index.crates.io-1949cf8c6b5b557f/fnv-1.0.7/Cargo.toml", "[package]\nname = \"fnv\"\nversion = \"1.0.7\"\n");
        assert_eq!(registry_dir_in(&home, "fnv", "1.0.7"), Some(home.join("registry/src/index.crates.io-1949cf8c6b5b557f/fnv-1.0.7")));
        assert!(index_entry_in(&home, "fnv", "1.0.7").is_some());
        // (and cargo's own name for crates.io's git index)
        put("registry/src/github.com-1ecc6299db9ec823/itoa-1.0.0/Cargo.toml", "[package]\nname = \"itoa\"\nversion = \"1.0.0\"\n");
        assert!(registry_dir_in(&home, "itoa", "1.0.0").is_some());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn version_1_root() {
        let l = parse("[root]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"fnv 1.0.7 (registry+https://github.com/rust-lang/crates.io-index)\"]\n\n[[package]]\nname = \"fnv\"\nversion = \"1.0.7\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n").unwrap();
        assert_eq!(l.packages.len(), 2);
        assert_eq!(l.packages[0].name, "app");
        assert_eq!(l.find(&l.packages[0].deps[0]), Some(1));
    }

    /// New edges written as cargo writes them: into a package's sorted `dependencies` (before `replace`), or as a new
    /// array; a name the lock has twice with its version, and a name and version it has twice with the source
    #[test]
    fn with_deps_writes_cargos_text() {
        let reg = CRATES_IO;
        let git = "git+https://example.com/fnv#0123";
        let text = format!(
            "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"itoa\",\n \"zz\",\n]\n\n\
             [[package]]\nname = \"fnv\"\nversion = \"1.0.7\"\nsource = \"{git}\"\n\n\
             [[package]]\nname = \"fnv\"\nversion = \"1.0.7\"\nsource = \"{reg}\"\nchecksum = \"ab\"\nreplace = \"fnv 1.0.7 ({git})\"\n\n\
             [[package]]\nname = \"itoa\"\nversion = \"1.0.0\"\nsource = \"{reg}\"\n\n\
             [[package]]\nname = \"syn\"\nversion = \"2.0.0\"\nsource = \"{reg}\"\n\n\
             [[package]]\nname = \"syn\"\nversion = \"3.0.0\"\nsource = \"{reg}\"\n\n\
             [[package]]\nname = \"zz\"\nversion = \"0.1.0\"\n"
        );
        let l = parse(&text).unwrap();
        let out = with_deps(&text, &l, &[(0, 5), (0, 4), (0, 1), (2, 3), (6, 3), (6, 3)]).unwrap();
        let want = text
            .replacen(" \"itoa\",\n", &format!(" \"fnv 1.0.7 ({git})\",\n \"itoa\",\n \"syn 2.0.0\",\n \"syn 3.0.0\",\n"), 1)
            .replacen("checksum = \"ab\"\n", "checksum = \"ab\"\ndependencies = [\n \"itoa\",\n]\n", 1)
            .replacen("name = \"zz\"\nversion = \"0.1.0\"\n", "name = \"zz\"\nversion = \"0.1.0\"\ndependencies = [\n \"itoa\",\n]\n", 1);
        assert_eq!(out, want);
        assert_eq!(parse(&out).unwrap().packages[0].deps.len(), 5);
        // (an array with a comment, and a lock whose last line has no newline)
        // (and an edge listed already, in a longer form than cargo's, is not added again)
        let text = format!(
            "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"zz\", # local\n]\n\n\
             [[package]]\nname = \"fnv\"\nversion = \"1.0.7\"\nsource = \"{git}\"\n\n\
             [[package]]\nname = \"q\"\nversion = \"0.1.0\"\ndependencies = [\n \"fnv 1.0.7 ({git})\",\n]\n\n\
             [[package]]\nname = \"zz\"\nversion = \"0.1.0\""
        );
        let l = parse(&text).unwrap();
        let out = with_deps(&text, &l, &[(0, 1), (2, 1), (3, 1)]).unwrap();
        let want = text
            .replacen(" \"zz\", # local\n", " \"fnv\",\n \"zz\",\n", 1)
            .replacen("name = \"zz\"\nversion = \"0.1.0\"", "name = \"zz\"\nversion = \"0.1.0\"\ndependencies = [\n \"fnv\",\n]\n", 1);
        assert_eq!(out, want);
    }

    /// An entry without a source that a path package and a registry package of one name and version both fit names
    /// the path package (a path package's entry never has its source), as cargo reads it
    #[test]
    fn find_prefers_the_path_package() {
        let l = parse(&format!(
            "version = 4\n\n[[package]]\nname = \"fnv\"\nversion = \"1.0.7\"\nsource = \"{CRATES_IO}\"\n\n[[package]]\nname = \"fnv\"\nversion = \"1.0.7\"\n"
        ))
        .unwrap();
        let d = |source: Option<&str>| LockDep { name: "fnv".into(), version: Some("1.0.7".into()), source: source.map(str::to_string) };
        assert_eq!(l.find(&d(None)), Some(1));
        assert_eq!(l.find(&d(Some(CRATES_IO))), Some(0));
    }
}
