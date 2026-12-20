// A fn nested in a fn body is that body's alone: the names written outside it keep naming what they name there,
// a prelude fn or type, or a variant a glob import brings in (#2317)
#![allow(non_camel_case_types, non_upper_case_globals)]

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    fast,
    slow,
}
use Mode::*;

fn quiet() -> u32 {
    fn drop<T>(_x: T) {
        println!("nested drop");
    }
    drop(1u8);
    3
}

fn pick() -> u32 {
    fn fast() -> u32 {
        10
    }
    const slow: u32 = 20;
    fast() + slow
}

fn count() -> usize {
    struct String;
    let _ = String;
    std::mem::size_of::<String>()
}

fn main() {
    let s = std::string::String::from("kept");
    drop(s);
    let m = fast;
    println!("{:?} {} {}", m, m == fast, std::mem::size_of_val(&m));
    let n = match slow {
        fast => 1,
        slow => 2,
    };
    println!("{} {}", n, slow == Mode::slow);
    println!("{} {}", quiet(), pick());
    let t = String::from("text");
    println!("{} {}", t, count());
}
