// A blanket impl's method beside an inherent one of the name: `impl<X> T for X {}` with a default `fn h(&self)` (or
// the impl's own `fn h(&self)`) and an inherent `fn h(&mut self)`, `a.h()` is the blanket impl's, which the probe
// reaches by `&` before the inherent method's `&mut`, where the impl's bounds hold of the type (a derived Clone or Copy,
// an impl of the program's trait, `where X: Clone`). Where they do not, as of `A<String>` for `X: Copy` or of `where
// Vec<X>: Clone`, it is the inherent method. Each case of part 225's regionck test that builds and has no module, at
// the top level with its names and its method's name given the case's suffix (a blanket impl is of every type), and run
#![allow(dead_code, unused)]
use std::fmt::Debug;
// g3/p01
struct AG3P01;
trait TG3P01 { fn h_g3p01(&self) -> i32 { 1 } }
impl<X> TG3P01 for X {}
impl AG3P01 { fn h_g3p01(&mut self) -> i32 { 2 } }
fn run_g3_p01() { let mut a = AG3P01; println!("{}", a.h_g3p01()); }
// g3/p02
struct AG3P02;
trait TG3P02 { fn h_g3p02(&self) -> i32 { 1 } }
impl<X: Copy> TG3P02 for X {}
impl AG3P02 { fn h_g3p02(&mut self) -> i32 { 2 } }
fn run_g3_p02() { let mut a = AG3P02; println!("{}", a.h_g3p02()); }
// g3/p03
#[derive(Clone, Copy)]
struct AG3P03;
trait TG3P03 { fn h_g3p03(&self) -> i32 { 1 } }
impl<X: Copy> TG3P03 for X {}
impl AG3P03 { fn h_g3p03(&mut self) -> i32 { 2 } }
fn run_g3_p03() { let mut a = AG3P03; println!("{}", a.h_g3p03()); }
// g3/p04
struct AG3P04;
trait TG3P04 { fn h_g3p04(self) -> i32 where Self: Sized { 1 } }
impl<X> TG3P04 for X {}
impl AG3P04 { fn h_g3p04(&self) -> i32 { 2 } }
fn run_g3_p04() { let a = AG3P04; println!("{}", a.h_g3p04()); }
// g3/p05
struct AG3P05;
trait TG3P05 { fn h_g3p05(&mut self) -> i32 { 1 } }
impl<X> TG3P05 for X {}
impl AG3P05 { fn h_g3p05(&self) -> i32 { 2 } }
fn run_g3_p05() { let mut a = AG3P05; println!("{}", a.h_g3p05()); }
// g3/p06
struct AG3P06;
trait TG3P06 { fn h_g3p06(&self) -> i32 { 1 } }
impl<X: std::fmt::Debug> TG3P06 for X {}
impl AG3P06 { fn h_g3p06(&mut self) -> i32 { 2 } }
fn run_g3_p06() { let mut a = AG3P06; println!("{}", a.h_g3p06()); }
// g3/p07
#[derive(Debug)]
struct AG3P07;
trait TG3P07 { fn h_g3p07(&self) -> i32 { 1 } }
impl<X: std::fmt::Debug> TG3P07 for X {}
impl AG3P07 { fn h_g3p07(&mut self) -> i32 { 2 } }
fn run_g3_p07() { let mut a = AG3P07; println!("{}", a.h_g3p07()); }
// g3/p08
struct AG3P08<Y>(Y);
trait TG3P08 { fn h_g3p08(&self) -> i32 { 1 } }
impl<X> TG3P08 for X {}
impl<Y> AG3P08<Y> { fn h_g3p08(&mut self) -> i32 { 2 } }
fn run_g3_p08() { let mut a = AG3P08(1u8); println!("{}", a.h_g3p08()); }
// g3/p10
struct AG3P10;
trait TG3P10 { fn h_g3p10(&self) -> i32 { 1 } }
impl<X> TG3P10 for X {}
impl AG3P10 { fn h_g3p10(&mut self) -> i32 { 2 } }
fn run_g3_p10() { let mut a = AG3P10; let r = &mut a; println!("{}", r.h_g3p10()); }
// g3/p11
struct AG3P11 { n: i32 }
trait TG3P11 { fn get(&self) -> i32 { 7 } }
impl<X> TG3P11 for X {}
impl AG3P11 { fn get(&mut self) -> i32 { self.n += 1; self.n } }
fn run_g3_p11() { let mut a = AG3P11 { n: 0 }; println!("{} {}", a.get(), a.n); }
// g3/p12
struct AG3P12;
trait TG3P12 { fn h_g3p12(&self) -> i32 { 1 } }
impl<X: ?Sized> TG3P12 for X {}
impl AG3P12 { fn h_g3p12(&mut self) -> i32 { 2 } }
fn run_g3_p12() { let mut a = AG3P12; println!("{}", a.h_g3p12()); }
// g5/p01
struct AG5P01;
trait TG5P01 { fn h_g5p01(&self) -> i32; }
impl<X> TG5P01 for X { fn h_g5p01(&self) -> i32 { 1 } }
impl AG5P01 { fn h_g5p01(&mut self) -> i32 { 2 } }
fn run_g5_p01() { let mut a = AG5P01; println!("{}", a.h_g5p01()); }
// g5/p02
struct AG5P02;
trait TG5P02 { fn h_g5p02(self) -> i32 where Self: Sized { 1 } }
impl<X> TG5P02 for X {}
impl AG5P02 { fn h_g5p02(&self) -> i32 { 2 } }
fn run_g5_p02() { let a = AG5P02; println!("{}", a.h_g5p02()); }
// g5/p03
struct AG5P03;
trait TG5P03 { fn h_g5p03(&mut self) -> i32 { 1 } }
impl<X> TG5P03 for X {}
impl AG5P03 { fn h_g5p03(&self) -> i32 { 2 } }
fn run_g5_p03() { let mut a = AG5P03; println!("{}", a.h_g5p03()); }
// g5/p04
#[derive(Clone)]
struct AG5P04;
trait TG5P04 { fn h_g5p04(&self) -> i32 { 1 } }
impl<X: Clone> TG5P04 for X {}
impl AG5P04 { fn h_g5p04(&mut self) -> i32 { 2 } }
fn run_g5_p04() { let mut a = AG5P04; println!("{}", a.h_g5p04()); }
// g5/p05
struct AG5P05;
trait TG5P05 { fn h_g5p05(&self) -> i32 { 1 } }
impl<X: Clone> TG5P05 for X {}
impl AG5P05 { fn h_g5p05(&mut self) -> i32 { 2 } }
fn run_g5_p05() { let mut a = AG5P05; println!("{}", a.h_g5p05()); }
// g5/p06
struct AG5P06;
trait UG5P06 {}
trait TG5P06 { fn h_g5p06(&self) -> i32 { 1 } }
impl<X: UG5P06> TG5P06 for X {}
impl AG5P06 { fn h_g5p06(&mut self) -> i32 { 2 } }
fn run_g5_p06() { let mut a = AG5P06; println!("{}", a.h_g5p06()); }
// g5/p07
struct AG5P07;
trait UG5P07 {}
impl UG5P07 for AG5P07 {}
trait TG5P07 { fn h_g5p07(&self) -> i32 { 1 } }
impl<X: UG5P07> TG5P07 for X {}
impl AG5P07 { fn h_g5p07(&mut self) -> i32 { 2 } }
fn run_g5_p07() { let mut a = AG5P07; println!("{}", a.h_g5p07()); }
// g5/p08
struct AG5P08;
trait TG5P08 { fn h_g5p08(&self) -> i32 { 1 } }
impl<X> TG5P08 for X where X: Clone {}
impl AG5P08 { fn h_g5p08(&mut self) -> i32 { 2 } }
fn run_g5_p08() { let mut a = AG5P08; println!("{}", a.h_g5p08()); }
// g5/p10
struct AG5P10;
trait TG5P10 { fn h_g5p10(&self) -> i32 { 1 } }
impl<X: ?Sized> TG5P10 for X {}
impl AG5P10 { fn h_g5p10(&mut self) -> i32 { 2 } }
fn run_g5_p10() { let mut a = AG5P10; let r = &mut a; println!("{}", r.h_g5p10()); }
// g5/p11
struct AG5P11<UG5P11>(UG5P11);
trait TG5P11 { fn h_g5p11(&self) -> i32 { 1 } }
impl<X: Copy> TG5P11 for X {}
impl<UG5P11> AG5P11<UG5P11> { fn h_g5p11(&mut self) -> i32 { 2 } }
fn run_g5_p11() { let mut a = AG5P11(3u8); println!("{}", a.h_g5p11()); }
// g5/p12
#[derive(Clone, Copy)]
struct AG5P12<UG5P12>(UG5P12);
trait TG5P12 { fn h_g5p12(&self) -> i32 { 1 } }
impl<X: Copy> TG5P12 for X {}
impl<UG5P12> AG5P12<UG5P12> { fn h_g5p12(&mut self) -> i32 { 2 } }
fn run_g5_p12() { let mut a = AG5P12(3u8); println!("{}", a.h_g5p12()); }
// g5/p13
#[derive(Clone, Copy)]
struct AG5P13<UG5P13>(UG5P13);
trait TG5P13 { fn h_g5p13(&self) -> i32 { 1 } }
impl<X: Copy> TG5P13 for X {}
impl<UG5P13> AG5P13<UG5P13> { fn h_g5p13(&mut self) -> i32 { 2 } }
fn run_g5_p13() { let mut a = AG5P13(String::new()); println!("{}", a.h_g5p13()); }
// g5/p14
struct AG5P14;
trait TG5P14 { fn h_g5p14(&self) -> i32 { 1 } }
impl<X> TG5P14 for X {}
impl AG5P14 { fn h_g5p14(&mut self) -> i32 { 2 } }
fn f_g5p14(a: &mut AG5P14) -> i32 { a.h_g5p14() }
fn run_g5_p14() { let mut a = AG5P14; println!("{}", f_g5p14(&mut a)); }
// g5/p15
struct AG5P15;
trait TG5P15 { fn h_g5p15(&self) -> i32 { 1 } }
impl<X> TG5P15 for X {}
impl AG5P15 { fn h_g5p15(&mut self) -> i32 { 2 } }
fn run_g5_p15() { let mut v = vec![AG5P15]; println!("{}", v[0].h_g5p15()); }
// g5/p16
struct AG5P16 { n: i32 }
trait TG5P16 { fn h_g5p16(&self) -> i32 { 1 } }
impl<X> TG5P16 for X {}
impl AG5P16 { fn h_g5p16(&mut self) -> i32 { self.n += 1; self.n } }
fn run_g5_p16() { let mut a = AG5P16 { n: 5 }; let x = a.h_g5p16(); println!("{} {}", x, a.n); }
// g5/p17
struct AG5P17;
trait TG5P17 { fn h_g5p17(&self, k: i32) -> i32 { k } }
impl<X> TG5P17 for X {}
impl AG5P17 { fn h_g5p17(&mut self, k: i32) -> i32 { k * 2 } }
fn run_g5_p17() { let mut a = AG5P17; println!("{}", a.h_g5p17(4)); }
// g5/p18
struct AG5P18;
trait TG5P18 { fn h_g5p18(&self) -> i32 { 1 } }
impl<X> TG5P18 for X {}
impl AG5P18 { fn h_g5p18(&mut self) -> i32 { 2 } }
fn run_g5_p18() { let mut a = AG5P18; println!("{}", AG5P18::h_g5p18(&mut a)); }
// g5/p19
#[derive(Debug)]
struct AG5P19;
trait TG5P19 { fn h_g5p19(&self) -> i32 { 1 } }
impl<X: Debug> TG5P19 for X {}
impl AG5P19 { fn h_g5p19(&mut self) -> i32 { 2 } }
fn run_g5_p19() { let mut a = AG5P19; println!("{}", a.h_g5p19()); }
// g5/p21
struct AG5P21;
trait TG5P21 { fn h_g5p21(&self) -> i32 { 1 } }
impl<X> TG5P21 for X {}
impl AG5P21 { fn h_g5p21(self) -> i32 { 2 } }
fn run_g5_p21() { let a = AG5P21; println!("{}", a.h_g5p21()); }
// g5/p22
struct AG5P22;
trait TG5P22 { fn h_g5p22(&self) -> i32 { 1 } }
impl<X> TG5P22 for X {}
impl AG5P22 { fn h_g5p22(&mut self) -> i32 { 2 } }
fn run_g5_p22() { let mut a = AG5P22; let s = &mut a; println!("{}", (*s).h_g5p22()); }
// g5/p23
#[derive(Clone)]
struct AG5P23;
trait TG5P23 { fn h_g5p23(&self) -> i32 { 1 } }
impl<X> TG5P23 for X where X: Clone {}
impl AG5P23 { fn h_g5p23(&mut self) -> i32 { 2 } }
fn run_g5_p23() { let mut a = AG5P23; println!("{}", a.h_g5p23()); }
// g5/p24
struct AG5P24;
trait TG5P24 { fn h_g5p24(&self) -> i32 { 1 } }
impl<X> TG5P24 for X where Vec<X>: Clone {}
impl AG5P24 { fn h_g5p24(&mut self) -> i32 { 2 } }
fn run_g5_p24() { let mut a = AG5P24; println!("{}", a.h_g5p24()); }
// g5/p25
struct AG5P25;
trait UG5P25 { fn u(&self) {} }
trait TG5P25 { fn h_g5p25(&self) -> i32 { 1 } }
impl<X> TG5P25 for X where X: UG5P25 {}
impl AG5P25 { fn h_g5p25(&mut self) -> i32 { 2 } }
fn run_g5_p25() { let mut a = AG5P25; println!("{}", a.h_g5p25()); }
// g5/p27
#[derive(Clone, Default)]
struct AG5P27;
trait TG5P27 { fn h_g5p27(&self) -> i32 { 1 } }
impl<X: Clone + Default> TG5P27 for X {}
impl AG5P27 { fn h_g5p27(&mut self) -> i32 { 2 } }
fn run_g5_p27() { let mut a = AG5P27; println!("{}", a.h_g5p27()); }
// g5/p28
#[derive(Clone)]
struct AG5P28;
trait TG5P28 { fn h_g5p28(&self) -> i32 { 1 } }
impl<X: Clone + Default> TG5P28 for X {}
impl AG5P28 { fn h_g5p28(&mut self) -> i32 { 2 } }
fn run_g5_p28() { let mut a = AG5P28; println!("{}", a.h_g5p28()); }
// g2/p15
struct AG2P15;
trait TG2P15 { fn h_g2p15(&self) -> i32 { 1 } }
impl<X> TG2P15 for X {}
impl AG2P15 { fn h_g2p15(&mut self) -> i32 { 2 } }
fn run_g2_p15() { let mut a = AG2P15; println!("{}", a.h_g2p15()); }
fn main() {
    run_g3_p01();
    run_g3_p02();
    run_g3_p03();
    run_g3_p04();
    run_g3_p05();
    run_g3_p06();
    run_g3_p07();
    run_g3_p08();
    run_g3_p10();
    run_g3_p11();
    run_g3_p12();
    run_g5_p01();
    run_g5_p02();
    run_g5_p03();
    run_g5_p04();
    run_g5_p05();
    run_g5_p06();
    run_g5_p07();
    run_g5_p08();
    run_g5_p10();
    run_g5_p11();
    run_g5_p12();
    run_g5_p13();
    run_g5_p14();
    run_g5_p15();
    run_g5_p16();
    run_g5_p17();
    run_g5_p18();
    run_g5_p19();
    run_g5_p21();
    run_g5_p22();
    run_g5_p23();
    run_g5_p24();
    run_g5_p25();
    run_g5_p27();
    run_g5_p28();
    run_g2_p15();
}
