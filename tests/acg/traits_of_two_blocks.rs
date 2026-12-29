// (the traits of two blocks that give one type a method of one name: each call is its own block's trait's)
#![allow(warnings)]
use std::fmt::Display;
struct S;
struct N(i32);
#[derive(Clone, Copy)]
struct C;
#[derive(Debug, Clone, PartialEq)]
struct V<T>(T);
trait G { fn g(&self) -> i32; fn h(&self) -> i32 { self.g() + 1 } }
impl G for N { fn g(&self) -> i32 { 1 } }
fn k1_main() {
    let x = 3i32;
    { trait A { fn t(&self) -> i32; } impl A for i32 { fn t(&self) -> i32 { 1 } } println!("{}", x.t()); }
    { trait B { fn t(&self) -> i32; } impl B for i32 { fn t(&self) -> i32 { 2 } } println!("{}", x.t()); }
}
fn k2_main() {
    let x = S;
    { trait A { fn t(&self) -> i32; } impl A for S { fn t(&self) -> i32 { 1 } } println!("{}", x.t()); }
    { trait B { fn t(&self) -> i32; } impl B for S { fn t(&self) -> i32 { 2 } } println!("{}", x.t()); }
}
fn k3_main() {
    { trait A { fn t() -> i32; } impl A for S { fn t() -> i32 { 1 } } println!("{}", S::t()); }
    { trait B { fn t() -> i32; } impl B for S { fn t() -> i32 { 2 } } println!("{}", S::t()); }
}
fn k4_main() {
    { trait T { fn t(&self) -> i32; } impl T for S { fn t(&self) -> i32 { 1 } } println!("{}", S.t()); }
    { trait T { fn t(&self) -> i32; } impl T for S { fn t(&self) -> i32 { 2 } } println!("{}", S.t()); }
    { trait T { fn t(&self) -> i32; } impl<X> T for X { fn t(&self) -> i32 { 3 } } println!("{} {}", S.t(), T::t(&S)); }
    { trait T { fn t(&self) -> i32 { 4 } } impl T for S {} println!("{} {}", S.t(), <S as T>::t(&S)); }
}
fn k5_a() { trait T { fn t(&self) -> i32; } impl T for S { fn t(&self) -> i32 { 1 } } println!("{}", S.t()); }
fn k5_b() { trait T { fn t(&self) -> i32; } impl T for S { fn t(&self) -> i32 { 2 } } println!("{}", S.t()); }
fn k5_c() { trait U { fn t(&self) -> i32; } impl U for S { fn t(&self) -> i32 { 3 } } println!("{}", S.t()); }
fn k5_main() { k5_a(); k5_b(); k5_c(); }
fn k6_main() {
    { trait T { type O; fn mk() -> Self::O; } impl T for i32 { type O = u8; fn mk() -> u8 { 9 } } println!("{} {}", <i32 as T>::mk(), i32::mk()); }
    { trait T { type O; fn mk() -> Self::O; } impl T for i32 { type O = String; fn mk() -> String { "s".into() } } println!("{} {}", <i32 as T>::mk(), i32::mk().len()); }
}
fn k7_main() {
    { trait A { fn t(&self) -> u8; } impl A for S { fn t(&self) -> u8 { 1 } } let v = S.t(); println!("{} {}", v, 1); }
    { trait B { fn t(&self) -> String; } impl B for S { fn t(&self) -> String { "b".into() } } let v = S.t(); println!("{}", v.len()); }
    { trait B { fn t(&self) -> String; } impl B for i32 { fn t(&self) -> String { "cc".into() } } let v = 3i32.t(); println!("{}", v.len()); }
    { trait C { fn t(&self) -> [u8; 2]; } impl C for i32 { fn t(&self) -> [u8; 2] { [4, 5] } } let v = 3i32.t(); println!("{:?}", v); }
}
fn k8_main() {
    { trait A { fn mk() -> u8; } impl A for S { fn mk() -> u8 { 1 } } let v = S::mk(); println!("{}", v); let f = S::mk; println!("{}", f()); }
    { trait B { fn mk() -> String; } impl B for S { fn mk() -> String { "b".into() } } let v = S::mk(); println!("{}", v.len()); let f = S::mk; println!("{}", f().len()); }
}
fn ka_main() {
    { trait P { fn show(&self) -> String; } impl<T: Display> P for T { fn show(&self) -> String { format!("a{}", self) } } println!("{} {}", 1.show(), "x".show()); }
    { trait P { fn show(&self) -> String; } impl<T: Display> P for T { fn show(&self) -> String { format!("b{}", self) } } println!("{} {}", 1.show(), "x".show()); }
    { trait P { fn show(&self) -> usize; } impl<T: Display> P for T { fn show(&self) -> usize { self.to_string().len() } } let v = 1.show(); println!("{} {}", v + 1, "x".show()); }
}
fn kb_a() -> i32 { trait T { fn t(&self) -> i32; } impl T for Vec<u8> { fn t(&self) -> i32 { 1 } } impl T for str { fn t(&self) -> i32 { 2 } } vec![1u8].t() * 10 + "a".t() }
fn kb_b() -> i32 { trait T { fn t(&self) -> i32; } impl T for Vec<u8> { fn t(&self) -> i32 { 3 } } impl T for str { fn t(&self) -> i32 { 4 } } vec![1u8].t() * 10 + "a".t() }
fn kb_c() -> i32 { trait T { fn t(&self) -> i32; } impl<X> T for Option<X> { fn t(&self) -> i32 { 5 } } impl T for (i32, i32) { fn t(&self) -> i32 { 6 } } Some(1).t() * 10 + (1, 2).t() }
fn kb_d() -> i32 { trait T { fn t(&self) -> i32; } impl<X> T for Option<X> { fn t(&self) -> i32 { 7 } } impl T for (i32, i32) { fn t(&self) -> i32 { 8 } } Some(1).t() * 10 + (1, 2).t() }
fn kb_main() { println!("{} {} {} {}", kb_a(), kb_b(), kb_c(), kb_d()); }
fn kd_main() {
    let w = N(5);
    { trait P { fn show(&self) -> String; } impl<T> P for T { fn show(&self) -> String { "a".into() } } println!("{} {}", w.show(), 3.show()); }
    { trait P { fn show(&self) -> usize; } impl P for N { fn show(&self) -> usize { 7 } } let v = w.show(); println!("{}", v + 1); let f = |s: &N| s.show(); println!("{}", f(&w)); }
    { trait Q { fn show(&self) -> bool; } impl<T: ?Sized> Q for T { fn show(&self) -> bool { true } } let v = w.show(); if v { println!("q {}", "x".show()); } let f = |s: &N| s.show(); println!("{}", f(&w)); }
    for i in 0..2 { trait R { fn show(&self) -> i32; } impl R for N { fn show(&self) -> i32 { 70 } } println!("{}", w.show() + i); }
    let c = || { trait R { fn show(&self) -> i32; } impl R for N { fn show(&self) -> i32 { 80 } } w.show() + 1 }; println!("{}", c());
    match 1 { 1 => { trait R { fn show(&self) -> &'static str; } impl R for N { fn show(&self) -> &'static str { "r1" } } println!("{}", w.show()); } _ => { trait R { fn show(&self) -> &'static str; } impl R for N { fn show(&self) -> &'static str { "r2" } } println!("{}", w.show()); } }
}
fn ke_a() { trait E { fn e(&self) -> i32; } impl<T: Copy + Into<i32>> E for V<T> { fn e(&self) -> i32 { self.0.into() } } println!("{}", V(3i32).e() + V(2u8).e()); }
fn ke_b() { trait E { fn e(&self) -> i32; } impl E for V<i32> { fn e(&self) -> i32 { 50 } } impl E for V<u8> { fn e(&self) -> i32 { 60 } } println!("{}", V(3i32).e() + V(2u8).e()); }
fn ke_c() { trait E { fn e(&self, o: &str) -> String; } impl<T: std::fmt::Debug> E for V<T> { fn e(&self, o: &str) -> String { format!("{:?}{}", self, o) } } println!("{}", V(3i32).e("z") + &V("k").e("y")); }
fn ke_d() { trait E { fn e(self) -> Self; } impl<T> E for V<T> { fn e(self) -> Self { self } } println!("{:?}", V(3i32).e().e()); }
fn ke_main() { ke_a(); ke_b(); ke_c(); ke_d(); }
fn kf_a() -> i32 { trait L { fn g(&mut self) -> i32; } impl L for N { fn g(&mut self) -> i32 { 1000 } } let mut s = N(1); s.g() + s.h() }
fn kf_b() -> i32 { trait L { fn k(&self) -> i32; } impl L for N { fn k(&self) -> i32 { self.g() * 10 } } let s = N(1); s.k() + s.h() }
fn kf_c() -> i32 { trait L { fn k(&self) -> i32; } impl L for N { fn k(&self) -> i32 { self.g() * 20 } } let s = N(1); fn q(s: &N) -> i32 { s.k() + s.h() } s.k() + s.h() + q(&s) }
fn kf_main() { println!("{} {} {}", kf_a(), kf_b(), kf_c()); }
fn kc_a() -> i32 { trait T { fn t(self) -> i32 where Self: Sized; fn u(&self) -> i32 { 1 } } impl T for C { fn t(self) -> i32 { self.u() } } fn g<X: T + Copy>(x: X) -> i32 { x.t() + x.u() } g(C) + C.t() + [C, C].iter().map(|s| s.t()).sum::<i32>() }
fn kc_b() -> i32 { trait T { fn t(self) -> i32 where Self: Sized; fn u(&self) -> i32 { 10 } } impl T for C { fn t(self) -> i32 { self.u() } } fn g<X: T + Copy>(x: X) -> i32 { x.t() + x.u() } g(C) + C.t() + [C, C].iter().map(|s| s.t()).sum::<i32>() }
fn kc_c() -> i32 { trait T { fn t(&self) -> i32; } impl T for C { fn t(&self) -> i32 { 100 } } let d: &dyn T = &C; let b: Box<dyn T> = Box::new(C); d.t() + b.t() + (&C).t() + (&&C).t() }
fn kc_main() { println!("{} {} {}", kc_a(), kc_b(), kc_c()); }
fn main() {
    k1_main();
    k2_main();
    k3_main();
    k4_main();
    k5_main();
    k6_main();
    k7_main();
    k8_main();
    ka_main();
    kb_main();
    kd_main();
    ke_main();
    kf_main();
    kc_main();
}
