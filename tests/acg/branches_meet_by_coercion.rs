// The type at which the branches of an `if` or a `match` and the elements of an array or a `vec!` meet where nothing
// expects one: each is coerced to the type of those before it, or those to its (rustc's CoerceMany)
#![allow(warnings)]
use std::fmt::Debug;
use std::ops::Deref;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Debug, Clone, Copy)]
struct N(u8);

#[derive(Debug)]
struct Own(String);
impl Deref for Own {
    type Target = String;
    fn deref(&self) -> &String {
        &self.0
    }
}

struct Noisy(u8);
impl Drop for Noisy {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

trait Name: Debug {
    fn name(&self) -> String;
}
trait Named: Name {
    fn twice(&self) -> String {
        self.name() + &self.name()
    }
}
impl Name for N {
    fn name(&self) -> String {
        format!("n{}", self.0)
    }
}
impl Named for N {}
impl Name for Noisy {
    fn name(&self) -> String {
        format!("noisy{}", self.0)
    }
}
impl Debug for Noisy {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Noisy({})", self.0)
    }
}

fn strings(i: u8) {
    let (s, own, shared) = (String::from("s"), Own(String::from("own")), Rc::new(String::from("rc")));
    let lit: &'static str = "lit";
    let a = if i == 0 { &s } else { "b" };
    let b = if i == 0 { "b" } else { &own };
    let c = match i { 0 => &lit, 1 => "c", _ => &s };
    let d = if i == 0 { &shared } else { &s };
    let e = match Some(&s).filter(|_| i == 1) { Some(x) => x, None => "none" };
    let f = if let Some(x) = [lit, "y"].iter().nth(i as usize) { x } else { "z" };
    println!("{} {} {} {} {} {}", a, b, c, d, e, f);
    for r in [&s, "x", &s[..1]].iter() { print!("{} ", r); }
    for r in vec![lit, &lit, &&lit].iter() { print!("{} ", r); }
    for r in [&s[..], &own, &shared, &&lit].iter() { print!("{} ", r); }
    println!("{}", (if i == 0 { &lit } else { "longer" }).len());
}

fn slices(i: u8) {
    let (mut v, mut a, b) = (vec![1u8, 2, 3], [4u8, 5], Box::new([6u8, 7]));
    let x = if i == 0 { &v } else { &a[..] };
    let y = match i { 0 => &a[..], 1 => &[], _ => &v };
    println!("{:?} {:?} {:?}", x, y, [&[], &v[1..], &*b, &a]);
    {
        let m = if i == 0 { &mut v } else { &mut a[..] };
        m[0] = 9;
        m.reverse();
    }
    let boxed: Box<[u8]> = Box::new([1]);
    println!("{:?} {:?} {:?}", v, a, vec![Box::new([1u8, 2]), boxed]);
}

fn references(i: u8) {
    let (mut n, m, b) = (N(1), N(2), Box::new(N(3)));
    println!("{:?} {:?}", if i == 0 { &b } else { &m }, [&m, &b]);
    {
        let unique = &mut n;
        let r = if i == 0 { unique } else { &m };
        println!("{:?}", r);
    }
    println!("{:?}", [&mut n, &m]);
}

fn objects(i: u8) {
    let (n, text, mut k) = (N(1), "text", N(5));
    let (d, debug): (&dyn Name, &dyn Debug) = (&N(2), &3u8);
    println!("{:?} {:?} {:?}", [&n, debug, &text], if i == 0 { &text } else { debug }, [debug, d]);
    println!("{}", match i { 0 => &n, 1 => d, _ => &n }.name());
    for x in [&mut k, &n, d].iter() { print!("{} ", x.name()); }
    let named: Rc<dyn Named> = Rc::new(N(7));
    let name: Rc<dyn Name> = Rc::new(Noisy(8));
    let both = [named.clone(), name];
    println!("{} {} {}", both[0].name(), both[1].name(), named.twice());
    let kept: Arc<dyn Debug> = Arc::new(1u8);
    println!("{:?}", if i == 0 { Arc::new("a") } else { kept });
    let pinned: Pin<Box<dyn Name>> = Box::pin(Noisy(9));
    let p = match i { 0 => Box::pin(N(6)), _ => pinned };
    println!("{}", p.name());
}

fn boxes(i: u8) {
    let object: Box<dyn Name> = Box::new(Noisy(1));
    let any: Box<dyn Debug> = Box::new(Noisy(2));
    let r = if i == 0 { Box::new(N(4)) } else { object };
    println!("{}", r.name());
    let all = vec![any, r];
    println!("{:?}", all);
    let f: Box<dyn Fn(u8) -> u8> = Box::new(|x| x);
    let fs = [Box::new(move |x| x + i), f];
    println!("{} {}", fs[0](1), fs[1](1));
}

fn main() {
    for i in 0..3 {
        println!("- {}", i);
        strings(i);
        slices(i);
        references(i);
        objects(i);
        boxes(i);
    }
}
