// `a.max(b)` and `a.min(b)` of two references are Ord's of the references, and a call beside a program's method of the name
#![allow(warnings)]
use std::cmp::{Ord, Ordering, Reverse};
#[derive(PartialEq, Eq, PartialOrd, Ord, Debug, Clone, Copy)]
struct W(i32);
#[derive(PartialEq, Eq, PartialOrd, Ord, Debug, Clone)]
struct V { major: u32, tag: String }
#[derive(PartialEq, Eq, Debug)]
struct H(i32);
impl PartialOrd for H { fn partial_cmp(&self, o: &H) -> Option<Ordering> { Some(self.cmp(o)) } }
impl Ord for H { fn cmp(&self, o: &H) -> Ordering { o.0.cmp(&self.0) } }
#[derive(PartialEq, Eq, PartialOrd, Ord, Debug, Clone, Copy)]
enum E { A, B(u8) }
#[derive(PartialEq, Eq, PartialOrd, Ord, Debug, Clone)]
struct G<T>(T);
fn v(n: u32) -> V { V { major: n, tag: String::from("t") } }
fn x00() {
    let r = (&W(1)).max(&W(2));
    println!("{:?}", r);
}
fn x01() {
    let (a, b) = (W(1), W(2)); let r = &a; let s = &b;
    println!("{:?}", r.max(s));
}
fn x02() {
    fn f<'a>(a: &'a V, b: &'a V) -> &'a V { a.max(b) } println!("{:?}", f(&v(1), &v(2)));
}
fn x03() {
    fn f<'a>(a: &'a V, b: &'a V) -> &'a str { a.min(b).tag.as_str() } println!("{:?}", f(&v(1), &v(2)));
}
fn x04() {
    let vs = [v(1), v(3), v(2)]; let m = vs.iter().fold(&vs[0], |a, b| a.max(b));
    println!("{:?}", m);
}
fn x05() {
    let vs = vec![v(1), v(3)]; let m = vs.iter().max().unwrap().max(&vs[0]);
    println!("{:?}", m.major);
}
fn x06() {
    println!("{:?}", (&H(1)).max(&H(2)));
}
fn x07() {
    let (a, b) = (H(1), H(2)); let r = &a;
    println!("{:?}", r.min(&b).0);
}
fn x08() {
    println!("{:?}", (&E::A).max(&E::B(1)));
}
fn x09() {
    println!("{:?}", (&G(1)).max(&G(2)));
}
fn x10() {
    fn f<'a, T: Ord>(a: &'a T, b: &'a T) -> &'a T { a.max(b) } println!("{:?} {:?}", f(&1, &2), f(&W(1), &W(3)));
}
fn x11() {
    fn f<'a, T: Ord>(a: &'a G<T>, b: &'a G<T>) -> &'a G<T> { a.max(b) } println!("{:?}", f(&G(1), &G(2)));
}
fn x12() {
    let (a, b) = (String::from("a"), String::from("b"));
    println!("{:?}", (&a).max(&b));
}
fn x13() {
    let (a, b) = (String::from("a"), String::from("b")); let r = &a;
    println!("{:?}", r.max(&b).len());
}
fn x14() {
    let (a, b) = ((1, "x"), (2, "y"));
    println!("{:?}", (&a).max(&b));
}
fn x15() {
    println!("{:?}", (1, 2).max((2, 1)));
}
fn x16() {
    let (a, b) = (vec![1], vec![2]); let r = &a;
    println!("{:?}", r.max(&b));
}
fn x17() {
    let s: &&str = &"b";
    println!("{:?}", s.max(&"z"));
}
fn x18() {
    let a: &i32 = &1;
    println!("{:?}", (&a).max(&&3));
}
fn x19() {
    let v = [1, 2];
    println!("{:?}", (&v[..]).max(&[2][..]));
}
fn x21() {
    let (a, b) = (Some(1), None);
    println!("{:?}", (&a).max(&b));
}
fn x22() {
    let (mut a, mut b) = (W(1), W(2)); let r = (&mut a).max(&mut b); r.0 = 9;
    println!("{:?} {:?}", a, b);
}
fn x23() {
    println!("{:?}", (&mut 3i32).max(&mut 4));
}
fn x24() {
    let (a, b) = (Box::new(W(1)), Box::new(W(2)));
    println!("{:?}", (&a).max(&b));
}
fn x25() {
    let (a, b) = (std::rc::Rc::new(W(1)), std::rc::Rc::new(W(2)));
    println!("{:?}", (&a).max(&b));
}
fn x26() {
    let (a, b) = (Reverse(1), Reverse(2));
    println!("{:?}", (&a).max(&b));
}
fn x27() {
    let (a, b) = ([1, 2], [2, 1]);
    println!("{:?}", (&a).max(&b));
}
fn x28() {
    let (a, b) = (std::time::Duration::from_secs(1), std::time::Duration::from_secs(2));
    println!("{:?}", (&a).max(&b));
}
fn x29() {
    let (a, b) = (std::path::PathBuf::from("a"), std::path::PathBuf::from("b"));
    println!("{:?}", (&a).max(&b));
}
fn x30() {
    let (a, b) = (W(1), W(2));
    println!("{:?}", (&a).clamp(&a, &b));
}
fn x31() {
    let (a, b) = (W(1), W(2)); let r = &a;
    println!("{:?}", (*r).max(b));
}
fn x32() {
    let (a, b) = (W(1), W(2)); let x: W = *(&a).max(&b);
    println!("{:?}", x);
}
fn x33() {
    let (a, b) = (v(1), v(2)); let x: V = (&a).max(&b).clone();
    println!("{:?}", x.major + 1);
}
fn x34() {
    let vs = [W(1), W(2)]; let m = vs.iter().copied().reduce(|a, b| a.max(b));
    println!("{:?}", m);
}
fn x35() {
    let vs = [W(1), W(2)]; let m = vs.iter().reduce(|a, b| a.max(b));
    println!("{:?}", m);
}
fn x36() {
    let vs = [v(1), v(2)]; let m = vs.iter().reduce(Ord::max);
    println!("{:?}", m);
}
fn x37() {
    let u = ();
    println!("{:?}", (&u).max(&()));
}
fn x38() {
    println!("{:?}", (&1.5f64).max(2.5));
}
mod beside_impls {
    trait Src {}
    impl Src for i32 {}
    impl Src for str {}
    trait Same {
        fn m(&self) -> u8 { 9 }
        fn cmp(&self, o: &Self) -> u8 { 9 }
        fn eq(&self, o: &Self) -> u8 { 9 }
        fn clone(&self) -> u8 { 9 }
        fn to_string(&self) -> u8 { 9 }
        fn partial_cmp(&self, o: &Self) -> u8 { 9 }
        fn lt(&self, o: &Self) -> u8 { 9 }
        fn hash(&self) -> u8 { 9 }
        fn add(self, o: i32) -> u8 where Self: Sized { 9 }
        fn neg(self) -> u8 where Self: Sized { 9 }
        fn into(self) -> u8 where Self: Sized { 9 }
        fn min(self, o: Self) -> u8 where Self: Sized { 9 }
    }
    impl<T: Src> Same for T {}
    use std::ops::{Add, Neg};
    pub fn m13() {
        let a: &i32 = &1;
        let s: &&str = &"b";
        println!("{:?}", s.min(&"a"));
    }
    pub fn m14() {
        let s: &&str = &"b";
        println!("{:?}", s.to_string());
    }
    pub fn m17() {
        let v: &Vec<i32> = &vec![1];
        println!("{:?}", v.min(&vec![0]));
    }
    pub fn m21() {
        let v: &Vec<i32> = &vec![1];
        println!("{:?}", v.lt(&vec![0]));
    }
    pub fn m23() {
        let s: &&str = &"b";
        println!("{:?}", s.max(&"z"));
    }
    pub fn m24() {
        let s: &&str = &"b";
        println!("{:?}", (&s).max(&&"z"));
    }
    pub fn m25() {
        let a: &i32 = &1;
        println!("{:?}", (&a).max(&&3));
    }
    pub fn m26() {
        println!("{:?}", (&mut 3i32).max(&mut 4));
    }
    pub fn m32() {
        println!("{:?}", (&(1, 2)).max(&(2, 1)));
    }
    pub fn m34() {
        let a: &i32 = &1;
        println!("{:?}", String::from("a").max("b".to_string()));
    }
    pub fn m35() {
        let a: &i32 = &1;
        println!("{:?}", (&String::from("a")).max(&"b".to_string()));
    }
    pub fn m40() {
        let v: &Vec<i32> = &vec![1];
        println!("{:?}", (&v[..]).max(&[2][..]));
    }
}
mod beside_no_impl {
    trait Src {}
    trait Same {
        fn m(&self) -> u8 { 9 }
        fn cmp(&self, o: &Self) -> u8 { 9 }
        fn eq(&self, o: &Self) -> u8 { 9 }
        fn clone(&self) -> u8 { 9 }
        fn to_string(&self) -> u8 { 9 }
        fn partial_cmp(&self, o: &Self) -> u8 { 9 }
        fn lt(&self, o: &Self) -> u8 { 9 }
        fn hash(&self) -> u8 { 9 }
        fn add(self, o: i32) -> u8 where Self: Sized { 9 }
        fn neg(self) -> u8 where Self: Sized { 9 }
        fn into(self) -> u8 where Self: Sized { 9 }
        fn min(self, o: Self) -> u8 where Self: Sized { 9 }
    }
    impl<T: Src> Same for T {}
    use std::ops::{Add, Neg};
    pub fn n05() {
        let a: &i32 = &1;
        println!("{:?}", a.lt(&&3));
    }
    pub fn n06() {
        let a: &i32 = &1;
        println!("{:?}", a.lt(&3));
    }
    pub fn n07() {
        let a: &i32 = &1;
        println!("{:?}", a.eq(&&3));
    }
    pub fn n08() {
        let a: &i32 = &1;
        println!("{:?}", a.eq(&3));
    }
    pub fn n11() {
        let a: &i32 = &1;
        println!("{:?}", a.add(1));
    }
    pub fn n12() {
        let a: &i32 = &1;
        println!("{:?}", a.neg());
    }
    pub fn n13() {
        let a: &i32 = &1;
        let s: &&str = &"b";
        println!("{:?}", s.min(&"a"));
    }
    pub fn n17() {
        let v: &Vec<i32> = &vec![1];
        println!("{:?}", v.min(&vec![0]));
    }
    pub fn n21() {
        let v: &Vec<i32> = &vec![1];
        println!("{:?}", v.lt(&vec![0]));
    }
    pub fn n23() {
        let s: &&str = &"b";
        println!("{:?}", s.max(&"z"));
    }
    pub fn n24() {
        let s: &&str = &"b";
        println!("{:?}", (&s).max(&&"z"));
    }
    pub fn n25() {
        let a: &i32 = &1;
        println!("{:?}", (&a).max(&&3));
    }
    pub fn n26() {
        println!("{:?}", (&mut 3i32).max(&mut 4));
    }
    pub fn n32() {
        println!("{:?}", (&(1, 2)).max(&(2, 1)));
    }
    pub fn n34() {
        let a: &i32 = &1;
        println!("{:?}", String::from("a").max("b".to_string()));
    }
    pub fn n35() {
        let a: &i32 = &1;
        println!("{:?}", (&String::from("a")).max(&"b".to_string()));
    }
    pub fn n40() {
        let v: &Vec<i32> = &vec![1];
        println!("{:?}", (&v[..]).max(&[2][..]));
    }
}
fn main() {
    x00();
    x01();
    x02();
    x03();
    x04();
    x05();
    x06();
    x07();
    x08();
    x09();
    x10();
    x11();
    x12();
    x13();
    x14();
    x15();
    x16();
    x17();
    x18();
    x19();
    x21();
    x22();
    x23();
    x24();
    x25();
    x26();
    x27();
    x28();
    x29();
    x30();
    x31();
    x32();
    x33();
    x34();
    x35();
    x36();
    x37();
    x38();
    beside_impls::m13();
    beside_impls::m14();
    beside_impls::m17();
    beside_impls::m21();
    beside_impls::m23();
    beside_impls::m24();
    beside_impls::m25();
    beside_impls::m26();
    beside_impls::m32();
    beside_impls::m34();
    beside_impls::m35();
    beside_impls::m40();
    beside_no_impl::n05();
    beside_no_impl::n06();
    beside_no_impl::n07();
    beside_no_impl::n08();
    beside_no_impl::n11();
    beside_no_impl::n12();
    beside_no_impl::n13();
    beside_no_impl::n17();
    beside_no_impl::n21();
    beside_no_impl::n23();
    beside_no_impl::n24();
    beside_no_impl::n25();
    beside_no_impl::n26();
    beside_no_impl::n32();
    beside_no_impl::n34();
    beside_no_impl::n35();
    beside_no_impl::n40();
}
