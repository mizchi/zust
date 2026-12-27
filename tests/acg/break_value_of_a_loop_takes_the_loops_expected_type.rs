use std::borrow::Cow;
use std::path::{Path, PathBuf};

// A `break v` out of a `loop` (or a labeled block) is checked against the type the loop is expected to have, as
// the arms of a `match` are: `Cow::Owned(p)` of a `PathBuf` is the `Cow<Path>` the function returns.
fn found(p: PathBuf) -> Option<Cow<'static, Path>> {
    loop {
        break Some(Cow::Owned(p));
    }
}

fn first_file<'a>(source: &'a Path, mut dir: PathBuf) -> Option<Cow<'a, Path>> {
    if source.is_absolute() {
        Some(Cow::Borrowed(source))
    } else {
        match Ok::<(), ()>(()) {
            Ok(()) => loop {
                let joined = dir.join(source);
                if joined.components().count() > 2 {
                    break Some(Cow::Owned(joined));
                }
                if !dir.pop() {
                    break None;
                }
            },
            Err(()) => None,
        }
    }
}

fn labeled(n: u32) -> Option<Cow<'static, Path>> {
    'done: {
        if n > 1 {
            break 'done Some(Cow::Owned(PathBuf::from(format!("/n/{n}"))));
        }
        None
    }
}

fn widened(n: u8) -> u64 {
    let mut i = 0u8;
    loop {
        i += 1;
        if i > n {
            break i.into();
        }
    }
}

// (not an unannotated `let`'s, whose type is what its breaks give: `[String; 1]`, which `[""]` is compared with)
fn unified() -> String {
    let t = loop {
        if false {
            break [String::from("Hello")];
        } else {
            break Default::default();
        };
    };
    assert_eq!(t, [""]);
    format!("{:?} {}", t, t.len())
}

fn main() {
    println!("{:?}", found(PathBuf::from("/b")));
    println!("{:?}", first_file(Path::new("/abs"), PathBuf::from("/x")));
    println!("{:?}", first_file(Path::new("f.rs"), PathBuf::from("/x/y")));
    println!("{:?}", first_file(Path::new("f.rs"), PathBuf::from("")));
    println!("{:?} {:?}", labeled(1), labeled(4));
    println!("{}", widened(6) * 1000);
    println!("{}", unified());
}
