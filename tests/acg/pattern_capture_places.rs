#![allow(unused_assignments, irrefutable_let_patterns, unreachable_patterns)]
struct Pair(String, String);
enum Wrapper {
    Only(i32, String),
}
fn read<'a, 'b>(x: &'a mut &'b [u8]) -> impl Fn() -> bool + 'b {
    || match *x {
        &[] => true,
        _ => false,
    }
}
fn main() {
    let a = Pair("first".to_owned(), "second".to_owned());
    let f = || {
        let Pair(_x, _) = a;
    };
    println!("{} {}", std::mem::size_of_val(&f), a.1);
    f();
    let b = Pair("one".to_owned(), "two".to_owned());
    let g = || match b {
        Pair(_, y) => y,
    };
    println!("{} {}", b.0, g());
    let c = Pair("if".to_owned(), "then".to_owned());
    let h = || {
        if let Pair(x, _) = c {
            println!("{}", x);
        }
    };
    h();
    println!("{}", c.1);
    let mut e = Wrapper::Only(42, String::new());
    let k = move || match e {
        Wrapper::Only(v, _) => v,
        _ => 0,
    };
    e = Wrapper::Only(12, String::new());
    println!("{}", k());
    let mut x = &mut false;
    let p = || match x {
        true => 1,
        false => 2,
    };
    let mut yes = true;
    x = &mut yes;
    println!("{}", p());
    let mut data: &[u8] = &[];
    let test = read(&mut data);
    println!("{}", test());
}
