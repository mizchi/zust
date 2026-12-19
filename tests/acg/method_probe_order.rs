// The probe order of method calls: by value, then `&`, then `&mut`, an inherent method first only within its own
// step, and of two traits' default methods of a name the one at the earlier step (whether the traits are named in the
// module or come through a glob import). Each case of part 224's regionck test that builds, at the top level with its
// names given the case's suffix, and run
#![allow(dead_code, unused)]
// g1/p01
struct AG1P01;
trait TG1P01 { fn h(&self) -> i32 { 1 } }
impl TG1P01 for AG1P01 {}
impl AG1P01 { fn h(&mut self) -> i32 { 2 } }
fn run_g1_p01() { let mut a = AG1P01; println!("{}", a.h()); }
// g1/p02
struct AG1P02(String);
trait TG1P02 { fn h(self) -> String where Self: Sized { String::from("trait") } }
impl TG1P02 for AG1P02 {}
impl AG1P02 { fn h(&self) -> String { self.0.clone() } }
fn run_g1_p02() { let a = AG1P02(String::from("inh")); println!("{}", a.h()); }
// g1/p03
struct AG1P03;
trait TG1P03 { fn h(&mut self) -> i32 { 1 } }
impl TG1P03 for AG1P03 {}
impl AG1P03 { fn h(&self) -> i32 { 2 } }
fn run_g1_p03() { let mut a = AG1P03; println!("{}", a.h()); }
// g1/p04
struct AG1P04;
trait TG1P04 { fn h(&self) -> i32 { 1 } }
impl TG1P04 for AG1P04 {}
impl AG1P04 { fn h(&mut self) -> i32 { 2 } }
fn run_g1_p04() { let a = AG1P04; println!("{}", (&a).h()); }
// g1/p05
struct AG1P05;
trait TG1P05 { fn h(&self) -> i32 { 1 } }
impl TG1P05 for AG1P05 {}
impl AG1P05 { fn h(&mut self) -> i32 { 2 } }
fn run_g1_p05() { let mut a = AG1P05; println!("{}", (&mut a).h()); }
// g1/p07
struct AG1P07;
trait TG1P07 { fn h(&self) -> i32; }
impl TG1P07 for AG1P07 { fn h(&self) -> i32 { 1 } }
impl AG1P07 { fn h(&mut self) -> i32 { 2 } }
fn run_g1_p07() { let mut a = AG1P07; println!("{}", a.h()); }
// g1/p08
struct AG1P08;
trait TG1P08 { fn h(&self) -> i32 { 1 } }
impl TG1P08 for AG1P08 {}
impl AG1P08 { fn h(&mut self) -> String { String::from("two") } }
fn run_g1_p08() { let mut a = AG1P08; let x = a.h(); println!("{}", x + 1); }
// g1/p09
struct AG1P09;
mod mG1P09 { pub trait TG1P09 { fn h(&self) -> i32 { 1 } } impl TG1P09 for super::AG1P09 {} }
impl AG1P09 { fn h(&mut self) -> i32 { 2 } }
fn run_g1_p09() { let mut a = AG1P09; println!("{}", a.h()); }
// g1/p10
struct AG1P10<X>(X);
trait TG1P10 { fn h(&self) -> i32 { 1 } }
impl<X> TG1P10 for AG1P10<X> {}
impl<X> AG1P10<X> { fn h(&mut self) -> i32 { 2 } }
fn run_g1_p10() { let mut a = AG1P10(5u8); println!("{}", a.h()); }
// g1/p11
struct AG1P11;
trait TG1P11 { fn h(&self) -> i32 { 1 } }
impl TG1P11 for AG1P11 {}
impl AG1P11 { fn h(&mut self) -> i32 { 2 } fn g(&mut self) -> i32 { self.h() } }
fn run_g1_p11() { let mut a = AG1P11; println!("{}", a.g()); }
// g1/p12
struct AG1P12;
trait TG1P12 { fn h(&self) -> i32 { 1 } }
impl TG1P12 for AG1P12 {}
impl AG1P12 { fn h(&mut self) -> i32 { 2 } fn g(&self) -> i32 { self.h() } }
fn run_g1_p12() { let a = AG1P12; println!("{}", a.g()); }
// g1/p13
struct AG1P13;
struct WG1P13 { a: AG1P13 }
trait TG1P13 { fn h(&self) -> i32 { 1 } }
impl TG1P13 for AG1P13 {}
impl AG1P13 { fn h(&mut self) -> i32 { 2 } }
fn run_g1_p13() { let mut w = WG1P13 { a: AG1P13 }; println!("{}", w.a.h()); }
// g1/p14
struct AG1P14;
trait TG1P14 { fn h(&self) -> i32 { 1 } }
impl TG1P14 for AG1P14 {}
impl AG1P14 { fn h(&mut self) -> i32 { 2 } }
fn run_g1_p14() { let mut b = Box::new(AG1P14); println!("{}", b.h()); }
// g1/p16
struct AG1P16;
trait TG1P16 { fn h(&self) -> i32 { 1 } }
impl TG1P16 for AG1P16 {}
impl AG1P16 { fn h(&mut self) -> i32 { 2 } }
fn run_g1_p16() { let a = AG1P16; println!("{}", a.h()); }
// g1/p17
struct AG1P17 { n: i32 }
trait TG1P17 { fn bump(&self) -> i32 { 10 } }
impl TG1P17 for AG1P17 {}
impl AG1P17 { fn bump(&mut self) -> i32 { self.n += 1; self.n } }
fn run_g1_p17() { let mut a = AG1P17 { n: 0 }; let x = a.bump(); let y = a.bump(); println!("{} {} {}", x, y, a.n); }
// g1/p19
struct AG1P19;
trait TG1P19 { fn h(&self) -> i32 { 1 } }
impl TG1P19 for AG1P19 {}
impl AG1P19 { fn h(&mut self) -> i32 { 2 } }
fn fG1P19(a: &mut AG1P19) -> i32 { a.h() }
fn run_g1_p19() { let mut a = AG1P19; println!("{}", fG1P19(&mut a)); }
// g1/p20
struct AG1P20;
trait TG1P20 { fn h(&self) -> i32 { 1 } }
impl TG1P20 for AG1P20 {}
impl AG1P20 { fn h(&mut self) -> i32 { 2 } }
fn run_g1_p20() { let mut v = vec![AG1P20, AG1P20]; println!("{}", v[0].h()); }
// g1/p21
struct AG1P21;
trait TG1P21 { fn h(&self) -> i32 { 1 } }
impl TG1P21 for AG1P21 {}
impl AG1P21 { fn h(&mut self) -> i32 { 2 } }
fn run_g1_p21() { let mut a = AG1P21; println!("{}", AG1P21::h(&mut a)); }
// g1/p22
struct AG1P22;
trait TG1P22 { fn h(&self) -> i32 { 1 } }
impl TG1P22 for AG1P22 {}
impl AG1P22 { fn h(&mut self) -> i32 { 2 } }
fn run_g1_p22() { let mut a = AG1P22; println!("{}", TG1P22::h(&a)); println!("{}", a.h()); }
// g1/p23
struct AG1P23;
trait TG1P23 { fn h(self: &Self) -> i32 { 1 } }
impl TG1P23 for AG1P23 {}
impl AG1P23 { fn h(self: &mut Self) -> i32 { 2 } }
fn run_g1_p23() { let mut a = AG1P23; println!("{}", a.h()); }
// g1/p24
#[derive(Clone, Copy)]
struct AG1P24;
trait TG1P24 { fn h(&self) -> i32 { 1 } }
impl TG1P24 for AG1P24 {}
impl AG1P24 { fn h(self) -> i32 { 2 } }
fn run_g1_p24() { let a = AG1P24; println!("{}", a.h()); println!("{}", (&a).h()); }
// g2/p01
trait TG2P01 { fn len(&mut self) -> usize { 99 } }
impl<X> TG2P01 for Vec<X> {}
fn run_g2_p01() { let mut v = vec![1]; println!("{}", v.len()); }
// g2/p02
trait TG2P02 { fn len(&self) -> usize { 99 } }
impl TG2P02 for Vec<i32> {}
fn run_g2_p02() { let v = vec![1]; println!("{}", v.len()); }
// g2/p04
struct AG2P04;
trait TG2P04 { fn h(&self) -> i32 { 1 } }
trait UG2P04 { fn h(&mut self) -> i32 { 2 } }
impl TG2P04 for AG2P04 {}
impl UG2P04 for AG2P04 {}
fn run_g2_p04() { let mut a = AG2P04; println!("{}", a.h()); }
// g2/p05
struct AG2P05;
trait TG2P05 { fn h(self) -> i32 where Self: Sized { 1 } }
trait UG2P05 { fn h(&self) -> i32 { 2 } }
impl TG2P05 for AG2P05 {}
impl UG2P05 for AG2P05 {}
fn run_g2_p05() { let a = AG2P05; println!("{}", a.h()); }
// g2/p07
struct AG2P07;
trait TG2P07 { fn h(&self) -> i32 { 1 } }
trait UG2P07 { fn h(&self) -> i32 { 2 } }
impl TG2P07 for AG2P07 {}
impl UG2P07 for AG2P07 {}
fn run_g2_p07() { let a = AG2P07; println!("{} {}", TG2P07::h(&a), <AG2P07 as UG2P07>::h(&a)); }
// g2/p08
enum EG2P08 { X }
trait TG2P08 { fn h(&self) -> i32 { 1 } }
impl TG2P08 for EG2P08 {}
impl EG2P08 { fn h(&mut self) -> i32 { 2 } }
fn run_g2_p08() { let mut e = EG2P08::X; println!("{}", e.h()); }
// g2/p09
use std::rc::Rc;
struct AG2P09;
trait TG2P09 { fn h(&self) -> i32 { 1 } }
impl TG2P09 for AG2P09 {}
impl AG2P09 { fn h(&mut self) -> i32 { 2 } }
fn run_g2_p09() { let r = Rc::new(AG2P09); println!("{}", r.h()); }
// g2/p10
struct AG2P10;
trait TG2P10 { fn h(&self) -> i32 { 1 } }
impl TG2P10 for AG2P10 {}
impl AG2P10 { fn h(&mut self) -> i32 { 2 } }
fn run_g2_p10() { let a = AG2P10; let r = &a; let rr = &r; println!("{}", rr.h()); }
// g2/p11
struct AG2P11;
trait TG2P11 { fn h(&self) -> i32 { 1 } }
impl TG2P11 for AG2P11 {}
impl AG2P11 { fn h(&self) -> i32 { 2 } }
fn run_g2_p11() { let a = AG2P11; println!("{}", a.h()); }
// g2/p12
struct AG2P12;
trait TG2P12 { fn h(&mut self) -> i32 { 1 } }
impl TG2P12 for AG2P12 {}
impl AG2P12 { fn h(&mut self) -> i32 { 2 } }
fn run_g2_p12() { let mut a = AG2P12; println!("{}", a.h()); }
// g2/p13
struct AG2P13;
trait TG2P13 { fn h(&self) -> i32; }
impl TG2P13 for AG2P13 { fn h(&self) -> i32 { 1 } }
impl AG2P13 { fn h(&mut self) -> i32 { 2 } }
fn fG2P13<X: TG2P13>(x: &mut X) -> i32 { x.h() }
fn run_g2_p13() { let mut a = AG2P13; println!("{}", fG2P13(&mut a)); }
// g2/p19
struct AG2P19;
struct BG2P19;
trait TG2P19 { fn h(&self) -> i32 { 1 } }
trait UG2P19 { fn h(&self) -> i32 { 2 } }
impl TG2P19 for AG2P19 {}
impl UG2P19 for BG2P19 {}
fn run_g2_p19() { println!("{} {}", AG2P19.h(), BG2P19.h()); }
// g2/p23
struct AG2P23;
trait TG2P23 { fn h(&self) -> i32 { 1 } }
impl TG2P23 for AG2P23 {}
impl AG2P23 { fn h(self: Box<Self>) -> i32 { 2 } }
fn run_g2_p23() { let b = Box::new(AG2P23); println!("{}", b.h()); }
// g2/p25
struct AG2P25;
trait TG2P25 { fn h(&self) -> i32 { 1 } }
impl TG2P25 for AG2P25 {}
impl AG2P25 { fn h(&mut self) -> i32 { 2 } }
fn run_g2_p25() { let mut a = [AG2P25, AG2P25]; println!("{}", a[1].h()); }
// g2/p26
struct AG2P26;
trait TG2P26 { fn h(&self) -> i32 { 1 } }
impl TG2P26 for &AG2P26 {}
impl AG2P26 { fn h(&self) -> i32 { 2 } }
fn run_g2_p26() { let a = AG2P26; println!("{} {}", a.h(), (&a).h()); }
// g2/p27
struct AG2P27;
trait TG2P27 { fn h(&self) -> i32 { 1 } }
impl TG2P27 for &mut AG2P27 {}
impl AG2P27 { fn h(&self) -> i32 { 2 } }
fn run_g2_p27() { let mut a = AG2P27; let r = &mut a; println!("{}", r.h()); }
// g2/p28
struct AG2P28;
trait TG2P28 { fn h(self) -> i32 where Self: Sized { 1 } }
impl TG2P28 for &AG2P28 {}
impl AG2P28 { fn h(&mut self) -> i32 { 2 } }
fn run_g2_p28() { let mut a = AG2P28; println!("{}", a.h()); }
// g4/p01
mod mG4P01 {
    struct AG4P01;
    trait TG4P01 { fn h(&self) -> i32 { 1 } }
    trait UG4P01 { fn h(&mut self) -> i32 { 2 } }
    impl TG4P01 for AG4P01 {}
    impl UG4P01 for AG4P01 {}
    pub fn main() { let mut a = AG4P01; println!("{}", a.h()); }
}
fn run_g4_p01() { mG4P01::main(); }
// g4/p02
mod mG4P02 {
    pub struct AG4P02;
    pub trait TG4P02 { fn h(&self) -> i32 { 1 } }
    pub trait UG4P02 { fn h(&mut self) -> i32 { 2 } }
    impl TG4P02 for AG4P02 {}
    impl UG4P02 for AG4P02 {}
}
use mG4P02::*;
fn run_g4_p02() { let mut a = AG4P02; println!("{}", a.h()); }
// g4/p03
struct AG4P03;
trait TG4P03 { fn h(&self) -> i32 { 1 } }
trait UG4P03 { fn h(&mut self) -> i32; }
impl TG4P03 for AG4P03 {}
impl UG4P03 for AG4P03 { fn h(&mut self) -> i32 { 2 } }
fn run_g4_p03() { let mut a = AG4P03; println!("{}", a.h()); }
// g4/p04
struct AG4P04;
trait TG4P04 { fn h(&self) -> i32; }
trait UG4P04 { fn h(&mut self) -> i32 { 2 } }
impl TG4P04 for AG4P04 { fn h(&self) -> i32 { 1 } }
impl UG4P04 for AG4P04 {}
fn run_g4_p04() { let mut a = AG4P04; println!("{}", a.h()); }
// g4/p05
struct AG4P05;
trait TG4P05 { fn h(&self) -> i32 { 1 } }
trait UG4P05 { fn h(&mut self) -> i32 { 2 } }
impl TG4P05 for AG4P05 {}
impl UG4P05 for AG4P05 {}
fn run_g4_p05() { let mut a = AG4P05; let r = &mut a; println!("{}", r.h()); }
// g4/p06
struct AG4P06;
trait TG4P06 { fn h(&self) -> i32 { 1 } }
trait UG4P06 { fn h(&mut self) -> i32 { 2 } }
impl TG4P06 for AG4P06 {}
impl UG4P06 for AG4P06 {}
fn run_g4_p06() { let a = AG4P06; let r = &a; println!("{}", r.h()); }
// g4/p07
struct AG4P07;
trait TG4P07 { fn h(self) -> i32 where Self: Sized { 1 } }
trait UG4P07 { fn h(&self) -> i32 { 2 } }
impl TG4P07 for AG4P07 {}
impl UG4P07 for AG4P07 {}
fn run_g4_p07() { let a = AG4P07; let r = &a; println!("{}", r.h()); }
// g4/p08
struct AG4P08;
trait TG4P08 { fn h(self) -> i32 where Self: Sized { 1 } }
trait UG4P08 { fn h(&mut self) -> i32 { 2 } }
impl TG4P08 for AG4P08 {}
impl UG4P08 for AG4P08 {}
fn run_g4_p08() { let mut a = AG4P08; let r = &mut a; println!("{}", r.h()); }
// g4/p10
struct AG4P10<X>(X);
trait TG4P10 { fn h(&self) -> i32 { 1 } }
trait UG4P10 { fn h(&mut self) -> i32 { 2 } }
impl<X> TG4P10 for AG4P10<X> {}
impl<X> UG4P10 for AG4P10<X> {}
fn run_g4_p10() { let mut a = AG4P10(1u8); println!("{}", a.h()); }
// g4/p11
struct AG4P11;
trait TG4P11 { fn h(&self) -> i32 { 1 } }
trait UG4P11 { fn h(&mut self) -> String { String::from("u") } }
impl TG4P11 for AG4P11 {}
impl UG4P11 for AG4P11 {}
fn run_g4_p11() { let mut a = AG4P11; let x: i32 = a.h(); println!("{}", x); }
// g4/p12
struct AG4P12;
trait UG4P12 { fn h(&mut self) -> i32 { 2 } }
trait TG4P12 { fn h(&self) -> i32 { 1 } }
impl UG4P12 for AG4P12 {}
impl TG4P12 for AG4P12 {}
fn run_g4_p12() { let mut a = AG4P12; println!("{}", a.h()); }
// g4/p13
struct AG4P13;
mod x { pub trait TG4P13 { fn h(&self) -> i32 { 1 } } impl TG4P13 for super::AG4P13 {} }
trait UG4P13 { fn h(&mut self) -> i32 { 2 } }
impl UG4P13 for AG4P13 {}
fn run_g4_p13() { let mut a = AG4P13; println!("{}", a.h()); }
// g4/p14
struct AG4P14;
trait TG4P14 { fn h(&self) -> i32 { 1 } }
trait UG4P14 { fn h(&mut self) -> i32 { 2 } }
impl TG4P14 for AG4P14 {}
impl UG4P14 for AG4P14 {}
fn g<X: TG4P14 + UG4P14>(x: &mut X) -> i32 { x.h() }
fn run_g4_p14() { let mut a = AG4P14; println!("{}", g(&mut a)); }
// s2/p_a6
struct AS2PA6;
trait TS2PA6 { fn h(&self) -> i32 { 1 } }
impl TS2PA6 for AS2PA6 {}
impl AS2PA6 { fn h(&mut self) -> i32 { 2 } }
fn run_s2_p_a6() { let mut a = AS2PA6; println!("{}", a.h()); }
fn main() {
    run_g1_p01();
    run_g1_p02();
    run_g1_p03();
    run_g1_p04();
    run_g1_p05();
    run_g1_p07();
    run_g1_p08();
    run_g1_p09();
    run_g1_p10();
    run_g1_p11();
    run_g1_p12();
    run_g1_p13();
    run_g1_p14();
    run_g1_p16();
    run_g1_p17();
    run_g1_p19();
    run_g1_p20();
    run_g1_p21();
    run_g1_p22();
    run_g1_p23();
    run_g1_p24();
    run_g2_p01();
    run_g2_p02();
    run_g2_p04();
    run_g2_p05();
    run_g2_p07();
    run_g2_p08();
    run_g2_p09();
    run_g2_p10();
    run_g2_p11();
    run_g2_p12();
    run_g2_p13();
    run_g2_p19();
    run_g2_p23();
    run_g2_p25();
    run_g2_p26();
    run_g2_p27();
    run_g2_p28();
    run_g4_p01();
    run_g4_p02();
    run_g4_p03();
    run_g4_p04();
    run_g4_p05();
    run_g4_p06();
    run_g4_p07();
    run_g4_p08();
    run_g4_p10();
    run_g4_p11();
    run_g4_p12();
    run_g4_p13();
    run_g4_p14();
    run_s2_p_a6();
}
