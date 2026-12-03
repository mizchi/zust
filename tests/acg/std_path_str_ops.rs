// Path = str in the prelude: join / push with AsRef<Path> arguments, read_dir as a method, fs::copy,
// BufRead::lines, the clone of a PathBuf, `&PathBuf` → `&Path`, OsStr's encoded bytes, env::args_os,
// [u8]::strip_prefix / strip_suffix, str::split_terminator and String::to_owned
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

trait Ext {
    fn strip2(&self, p: &str) -> Option<&OsStr>;
    fn split2(&self, i: usize) -> (&OsStr, &OsStr);
}

impl Ext for OsStr {
    fn strip2(&self, p: &str) -> Option<&OsStr> {
        let bytes = self.as_encoded_bytes();
        bytes.strip_prefix(p.as_bytes()).map(|s| unsafe { Self::from_encoded_bytes_unchecked(s) })
    }
    fn split2(&self, i: usize) -> (&OsStr, &OsStr) {
        let b = self.as_encoded_bytes();
        unsafe { (OsStr::from_encoded_bytes_unchecked(&b[..i]), Self::from_encoded_bytes_unchecked(&b[i..])) }
    }
}

fn takes_path(p: &Path) -> usize {
    p.as_os_str().len()
}

struct PathLen(usize);

impl From<&Path> for PathLen {
    fn from(path: &Path) -> Self {
        Self(path.as_os_str().len())
    }
}

type PathSize = PathLen;

fn path_size(path: impl Into<PathSize>) -> PathSize {
    path.into()
}

fn os_string(arg: impl Into<OsString>) -> OsString {
    arg.into()
}

fn qualified_os_string(arg: impl Into<std::ffi::OsString>) -> OsString {
    arg.into()
}

struct IgnoreAssignment;

impl From<()> for IgnoreAssignment {
    fn from(_: ()) -> Self {
        Self
    }
}

fn main() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("zust_path_ops_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;
    let name = String::from("a.txt");
    let a = dir.join(&name);
    let mut f = File::create(&a)?;
    f.write_all(b"one\ntwo\r\n")?;
    drop(f);
    let mut b = dir.clone();
    b.push(String::from("b") + ".txt");
    let n = fs::copy(&a, &b)?;
    println!("copied {}", n);
    let directory_error = fs::copy(&dir, &b).unwrap_err();
    let nul_error = fs::copy("bad\0name", &b).unwrap_err();
    println!("{:?} {}", directory_error.kind(), directory_error);
    println!("{:?} {}", nul_error.kind(), nul_error);
    let r = BufReader::new(File::open(&b)?);
    for line in r.lines() {
        println!("line {:?}", line?);
    }
    let mut names: Vec<String> = Vec::new();
    for e in dir.read_dir()? {
        names.push(e?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    println!("{:?}", names);
    let p: &Path = &b;
    println!("{}", takes_path(&b) == takes_path(p));
    let q: PathBuf = p.join(Path::new("c")).join(&PathBuf::from("d"));
    let mut literal = PathBuf::from("a");
    literal.push("b");
    assert_eq!(literal.as_os_str(), Path::new("a").join("b").as_os_str());
    assert_eq!(<PathLen as From<&Path>>::from(&literal).0, 3);
    assert_eq!(path_size(literal.as_path()).0, 3);
    let mut assigned: &Path = Path::new("old");
    assert_eq!(assigned.as_os_str(), "old");
    let _ = IgnoreAssignment::from(assigned = &literal);
    assert_eq!(assigned.as_os_str(), literal.as_os_str());
    println!("{}", q.ends_with("b.txt/c/d"));
    let stem = b.file_stem().unwrap().to_string_lossy();
    println!("{}", stem);
    fs::remove_dir_all(&dir)?;

    let o = OsStr::new("--flag");
    assert_eq!(os_string(String::from("owned")), "owned");
    assert_eq!(os_string("borrowed"), "borrowed");
    assert_eq!(qualified_os_string(String::from("qualified")), "qualified");
    println!("{:?} {:?}", o.strip2("--"), o.strip2("x"));
    println!("{:?}", o.split2(3));
    println!("{}", Path::new("x.pc").extension() == Some(OsStr::new("pc")));
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    println!("{}", args.len());
    let v = [1u8, 2, 3];
    println!("{:?} {:?} {:?}", v.strip_suffix(&[3]), v[..].strip_prefix(&[2]), v.strip_prefix(&[1, 2]));
    for part in "a\"b\"".split_terminator('"') {
        println!("[{}]", part);
    }
    println!("{:?}", "x,y,".split_terminator(',').rev().collect::<Vec<_>>());
    let mut mixed = ",x".split_terminator(',');
    assert_eq!(mixed.next_back(), Some("x"));
    assert_eq!(mixed.next(), Some(""));
    assert_eq!(mixed.next(), None);
    let mut unicode = "éaéébé".split_terminator('é');
    assert_eq!(unicode.next_back(), Some("b"));
    assert_eq!(unicode.next(), Some(""));
    assert_eq!(unicode.next_back(), Some(""));
    assert_eq!(unicode.next(), Some("a"));
    assert_eq!(unicode.next(), None);
    let parts: Vec<&str> = "a🦀b🦀c".split_terminator('🦀').collect();
    assert_eq!(parts, vec!["a", "b", "c"]);
    let libs = vec![String::from("ssl")];
    let mut order: Vec<String> = Vec::new();
    for lib in &libs {
        order.push(lib.to_owned());
    }
    println!("{:?}", order);
    Ok(())
}
