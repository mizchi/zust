// std::fmt::write(out, args): a fmt::Write destination written through format_args!, apart from ptr::write
use std::fmt::{self, Write, /* comment */ write as write2};

struct Upper {
    s: String,
}

impl Write for Upper {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.s.push_str(&s.to_uppercase());
        Ok(())
    }
}

fn put(w: &mut Upper, args: fmt::Arguments<'_>) -> fmt::Result {
    fmt::write(w, args)
}

fn write() -> u8 {
    5
}

mod local {
    mod fmt {
        pub fn write() -> u8 {
            17
        }
    }
    pub fn write_value() -> u8 {
        fmt::write()
    }
}

fn main() {
    let mut s = String::new();
    std::fmt::write(&mut s, format_args!("{}-{}", 1, "two")).unwrap();
    println!("{}", s);
    let mut u = Upper { s: String::new() };
    put(&mut u, format_args!("hello {}", "world")).unwrap();
    println!("{}", u.s);
    let mut x = 0u32;
    unsafe { std::ptr::write(&mut x, 7) };
    println!("{}", x);
    let mut s = String::new();
    std::fmt ::write(&mut s, format_args!("spaced")).unwrap();
    println!("{} {} {}", s, write(), local::write_value());
    let mut alias = String::new();
    write2(&mut alias, format_args!("alias")).unwrap();
    fmt /* comment */ ::write(&mut alias, format_args!(" path")).unwrap();
    println!("{}", alias);
}
