// A trait with impls for references only (`impl T for &str`): a method call takes its receiver by reference where the
// impl's Self is that reference, through what the receiver derefs to, as rustc's probe does
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq)]
struct St(i32);

trait T {
    fn by_value(self) -> String;
    fn by_ref(&self) -> usize;
    fn provided(self) -> u8
    where
        Self: Sized,
    {
        7
    }
}

impl<'a> T for &'a str {
    fn by_value(self) -> String { format!("str {}", self) }
    fn by_ref(&self) -> usize { self.len() }
}

impl<'a> T for &'a [i32] {
    fn by_value(self) -> String { format!("slice {:?}", self) }
    fn by_ref(&self) -> usize { self.len() + 10 }
}

impl<'a> T for &'a St {
    fn by_value(self) -> String { format!("st {:?}", self) }
    fn by_ref(&self) -> usize { self.0 as usize + 20 }
}

impl<'a> T for &'a mut i64 {
    fn by_value(self) -> String { *self += 1; format!("i64 {}", self) }
    fn by_ref(&self) -> usize { **self as usize + 30 }
}

impl<'a> T for &'a i32 {
    fn by_value(self) -> String { format!("i32 {}", self) }
    fn by_ref(&self) -> usize { **self as usize + 40 }
}

impl<'a> T for &'a Box<St> {
    fn by_value(self) -> String { format!("box {:?}", self) }
    fn by_ref(&self) -> usize { self.0 as usize + 50 }
}

impl<'a> T for &'a fn(i32) -> i32 {
    fn by_value(self) -> String { format!("fn {}", self(1)) }
    fn by_ref(&self) -> usize { self(2) as usize + 60 }
}

fn generic<A: T>(a: A) -> String {
    a.by_value()
}

fn provided<A: T>(a: A) -> (u8, u8) where A: Copy {
    (a.provided(), <A as T>::provided(a))
}

fn main() {
    println!("{} {} {}", "ab".by_value(), "ab".by_ref(), "ab".provided());
    let s = String::from("xyz");
    println!("{} {}", s.by_value(), s.provided());
    let b: Box<str> = "boxed".into();
    println!("{} {}", b.by_value(), Rc::<str>::from("rc").by_value());

    let v = vec![1, 2, 3];
    println!("{} {} {}", v.by_value(), v[1..].by_value(), v.provided());
    println!("{} {}", [4, 5].by_value(), generic(&v[..1]));
    let c = RefCell::new(vec![6]);
    println!("{} {}", c.borrow().by_value(), (&c.borrow()[..]).by_ref());

    let st = St(1);
    println!("{} {}", st.by_value(), st.provided());
    println!("{} {}", Rc::new(St(2)).by_value(), Box::new(St(3)).by_value());
    let m = Mutex::new(St(4));
    println!("{}", m.lock().unwrap().by_value());
    println!("{} {}", vec![St(5)][0].by_value(), (&st).by_ref());

    let mut n = 1i64;
    println!("{}", n.by_value());
    println!("{}", (&mut n).by_ref());
    let i = 8;
    println!("{} {} {}", i.by_value(), 9.by_value(), (i + 1).by_value());

    // in a closure that a generic fn of std's calls with a reference to the receiver
    let b = Box::new(St(7));
    let bs = vec![&b, &b];
    println!("{} {}", bs.iter().map(|x| x.provided() as usize).sum::<usize>(), bs.iter().map(|x| x.by_ref()).max().unwrap());
    println!("{:?}", bs.iter().map(|x| x.by_value()).collect::<Vec<_>>());
    let f: fn(i32) -> i32 = |x| x + 1;
    println!("{} {} {} {:?}", f.by_value(), (&f).by_ref(), generic(&f), provided(&f));
}
