// Paths that name a fn std has and zustc has no item for, used as values.
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

#[derive(Default, Debug)]
struct Info {
    n: u32,
    name: String,
}

#[derive(Debug)]
struct Hand(u8);
impl Default for Hand {
    fn default() -> Hand {
        Hand(7)
    }
}

fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> (PathBuf, PathBuf) {
    let from = from.as_ref();
    let to = to.as_ref();
    let [from, to] = [from, to].map(Path::to_owned);
    (from, to)
}

fn own_path(path: &Path, text: &str) -> (PathBuf, String) {
    let path = path;
    (path.to_owned(), text.to_owned())
}

fn make<T: Default>() -> Vec<T> {
    std::iter::repeat_with(T::default).take(2).collect()
}

fn call<A, F: FnMut() -> A>(mut f: F) -> A {
    f()
}

fn main() {
    // a derive's Default
    let infos: Box<[Info]> = std::iter::repeat_with(Info::default).take(2).collect();
    println!("{infos:?}");
    // std's
    let v: Vec<u32> = std::iter::repeat_with(u32::default).take(2).collect();
    println!("{v:?}");
    let s: Vec<String> = std::iter::repeat_with(String::default).take(2).collect();
    println!("{s:?}");
    let o: Option<String> = None;
    println!("{:?}", o.unwrap_or_else(String::default));
    println!("{} {:?} {}", call(u64::default), call(Info::default), call(bool::default));
    // a hand-written one, as before
    println!("{:?} {:?}", call(Hand::default), make::<Hand>());
    // through a type parameter
    println!("{:?} {:?} {:?}", make::<u8>(), make::<String>(), make::<Info>());
    // as a fn pointer
    let f: fn() -> Info = Info::default;
    let g = u16::default;
    println!("{:?} {}", f(), g());

    let data: Option<Box<u32>> = Some(Box::new(7));
    let p = data.map_or(std::ptr::null_mut(), Box::into_raw);
    println!("{}", unsafe { *p });
    drop(unsafe { Box::from_raw(p) });
    let none: Option<Box<String>> = None;
    println!("{}", none.map_or(std::ptr::null_mut(), Box::into_raw).is_null());
    let raws: Vec<*mut String> = vec![Box::new("a".to_string()), Box::new("b".to_string())].into_iter().map(Box::into_raw).collect();
    for r in raws {
        let b = unsafe { Box::from_raw(r) };
        println!("{b}");
    }

    println!("{:?}", rename("a/b", "c"));
    let (path, text) = own_path(Path::new("nested/a"), "plain");
    println!("{} {} {}", path.display(), text, Path::new("direct/b").to_owned().display());
    let owned: Vec<PathBuf> = vec![Path::new("x"), Path::new("y/z")].into_iter().map(Path::to_owned).collect();
    println!("{owned:?} {}", owned[1].join("w").display());

    let n = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    println!("{}", n >= 1);
    match std::thread::available_parallelism() {
        Ok(n) => println!("{}", n.get() >= 1),
        Err(e) => println!("err {e}"),
    }
}
