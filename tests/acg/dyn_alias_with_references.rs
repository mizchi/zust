// Trait objects whose types are written by different aliases of one type, with references written in both.
use std::io;

mod writer {
    // (ar_archive_writer: `Result` here, `io::Result` where it is called)
    use std::io::Result;

    pub fn symbols(names: &[&str], f: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<bool> {
        for n in names {
            f(n.as_bytes())?;
        }
        Ok(true)
    }

    pub fn first(f: &dyn Fn(&u8) -> Result<&u8>) -> u8 {
        *f(&7).unwrap()
    }

    pub fn count(it: &mut dyn Iterator<Item = Result<&[u8]>>) -> usize {
        it.map(|x| x.unwrap().len()).sum()
    }

    pub fn nested(f: &dyn Fn(&str) -> Box<dyn Fn(&u8) -> Result<()> + Send>) -> bool {
        f("a")(&1).is_ok()
    }

    pub fn full(f: &dyn Fn(&u8, (&str, &[&str])) -> Result<Vec<(u8, String)>>) -> usize {
        f(&1, ("b", &["c"])).unwrap().len()
    }
}

fn symbols(names: &[&str], f: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<bool> {
    writer::symbols(names, f)
}
fn first(f: &dyn Fn(&u8) -> io::Result<&u8>) -> u8 {
    writer::first(f)
}
fn count(it: &mut dyn Iterator<Item = io::Result<&[u8]>>) -> usize {
    writer::count(it)
}
fn nested(f: &dyn Fn(&str) -> Box<dyn Fn(&u8) -> io::Result<()> + Send>) -> bool {
    writer::nested(f)
}
fn full(f: &dyn Fn(&u8, (&str, &[&str])) -> Result<Vec<(u8, String)>, io::Error>) -> usize {
    let f: &dyn Fn(&u8, (&str, &[&str])) -> io::Result<Vec<(u8, String)>> = f;
    writer::full(f)
}

fn main() {
    let mut len = 0;
    let done = symbols(&["ab", "cde"], &mut |n| {
        len += n.len();
        Ok(())
    });
    println!("{:?} {len}", done.unwrap());
    let failed = symbols(&["ab"], &mut |_| Err(io::Error::other("no")));
    println!("{}", failed.unwrap_err());
    println!("{}", first(&|x| Ok(x)));
    println!("{}", count(&mut vec![Ok(&b"ab"[..]), Ok(&b"c"[..])].into_iter()));
    println!("{}", nested(&|_| Box::new(|_| Ok(()))));
    println!("{}", full(&|a, (b, c)| Ok(vec![(*a, b.to_string()), (2, c[0].to_string())])));
}
