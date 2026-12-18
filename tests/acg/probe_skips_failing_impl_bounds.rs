#![allow(dead_code, unused)]
use std::fmt::Display;
use std::ops::Deref;
use std::ops::DerefMut;
use std::rc::Rc;
use std::sync::Arc;
// g1/p01
trait RepG1P01<AG1P01> { fn get_g1p01(&self) -> AG1P01; }
impl<AG1P01: Clone + 'static> RepG1P01<AG1P01> for Box<AG1P01> { fn get_g1p01(&self) -> AG1P01 { (**self).clone() } }
fn repeater_g1p01<AG1P01: Clone + 'static>(v: Box<AG1P01>) -> Box<dyn RepG1P01<AG1P01> + 'static> { Box::new(v) as Box<dyn RepG1P01<AG1P01> + 'static> }
fn run_g1_p01() { let y = repeater_g1p01(Box::new(3)); println!("{}", y.get_g1p01()); }
// g1/p02
impl<TG1P02> Deref for WG1P02<TG1P02> { type Target = TG1P02; fn deref(&self) -> &TG1P02 { &self.0 } }
struct WG1P02<TG1P02>(TG1P02);
struct NG1P02;
impl<TG1P02: Clone> WG1P02<TG1P02> { fn get_g1p02(&self) -> i32 { 1 } }
impl NG1P02 { fn get_g1p02(&self) -> i32 { 2 } }
fn run_g1_p02() { let w = WG1P02(NG1P02); println!("{}", w.get_g1p02()); }
// g1/p03
trait TrG1P03 { fn get_g1p03(&self) -> i32; }
struct NG1P03;
impl<TG1P03: Clone> TrG1P03 for Box<TG1P03> { fn get_g1p03(&self) -> i32 { 1 } }
impl TrG1P03 for NG1P03 { fn get_g1p03(&self) -> i32 { 2 } }
fn run_g1_p03() { let b = Box::new(NG1P03); println!("{}", b.get_g1p03()); }
// g1/p04
impl<TG1P04> Deref for WG1P04<TG1P04> { type Target = TG1P04; fn deref(&self) -> &TG1P04 { &self.0 } }
struct WG1P04<TG1P04>(TG1P04);
struct NG1P04;
trait TrG1P04 { fn get_g1p04(&self) -> i32; }
impl<TG1P04: Clone> WG1P04<TG1P04> { fn get_g1p04(&self) -> i32 { 1 } }
impl TrG1P04 for NG1P04 { fn get_g1p04(&self) -> i32 { 2 } }
fn run_g1_p04() { let w = WG1P04(NG1P04); println!("{}", w.get_g1p04()); }
// g1/p05
impl<TG1P05> Deref for WG1P05<TG1P05> { type Target = TG1P05; fn deref(&self) -> &TG1P05 { &self.0 } }
struct WG1P05<TG1P05>(TG1P05);
struct NG1P05;
impl<TG1P05> WG1P05<TG1P05> where TG1P05: Clone { fn get_g1p05(&self) -> i32 { 1 } }
impl NG1P05 { fn get_g1p05(&self) -> i32 { 2 } }
fn run_g1_p05() { let w = WG1P05(NG1P05); println!("{}", w.get_g1p05()); }
// g1/p06
impl<TG1P06> Deref for WG1P06<TG1P06> { type Target = TG1P06; fn deref(&self) -> &TG1P06 { &self.0 } }
struct WG1P06<TG1P06>(TG1P06);
struct NG1P06;
trait UG1P06 {}
impl<TG1P06: UG1P06> WG1P06<TG1P06> { fn get_g1p06(&self) -> i32 { 1 } }
impl NG1P06 { fn get_g1p06(&self) -> i32 { 2 } }
fn run_g1_p06() { let w = WG1P06(NG1P06); println!("{}", w.get_g1p06()); }
// g1/p07
struct WG1P07<TG1P07>(TG1P07);
impl<TG1P07> Deref for WG1P07<TG1P07> { type Target = TG1P07; fn deref(&self) -> &TG1P07 { &self.0 } }
impl<TG1P07> DerefMut for WG1P07<TG1P07> { fn deref_mut(&mut self) -> &mut TG1P07 { &mut self.0 } }
struct NG1P07 { n: i32 }
impl<TG1P07: Clone> WG1P07<TG1P07> { fn bump_g1p07(&mut self) -> i32 { 1 } }
impl NG1P07 { fn bump_g1p07(&mut self) -> i32 { self.n += 5; self.n } }
fn run_g1_p07() { let mut w = WG1P07(NG1P07 { n: 0 }); let a = w.bump_g1p07(); println!("{} {}", a, w.0.n); }
// g1/p09
impl<TG1P09> Deref for WG1P09<TG1P09> { type Target = TG1P09; fn deref(&self) -> &TG1P09 { &self.0 } }
struct WG1P09<TG1P09>(TG1P09);
impl<TG1P09: Copy> WG1P09<TG1P09> { fn len(&self) -> usize { 1 } }
fn run_g1_p09() { let w = WG1P09(String::from("hello")); println!("{}", w.len()); }
// g1/p10
impl<TG1P10> Deref for WG1P10<TG1P10> { type Target = TG1P10; fn deref(&self) -> &TG1P10 { &self.0 } }
struct WG1P10<TG1P10>(TG1P10);
struct NG1P10;
impl<TG1P10: Clone> WG1P10<TG1P10> { fn get_g1p10(&self) -> i32 { 1 } }
impl NG1P10 { fn get_g1p10(&self) -> i32 { 2 } }
fn run_g1_p10() { let w = WG1P10(WG1P10(NG1P10)); println!("{}", w.get_g1p10()); }
// g1/p11
trait TrG1P11 { fn get_g1p11(&self) -> i32; }
struct NG1P11;
impl<TG1P11: Clone> TrG1P11 for Rc<TG1P11> { fn get_g1p11(&self) -> i32 { 1 } }
impl TrG1P11 for NG1P11 { fn get_g1p11(&self) -> i32 { 2 } }
fn run_g1_p11() { let b = Rc::new(NG1P11); println!("{}", b.get_g1p11()); }
// g1/p12
trait TrG1P12 { fn get_g1p12(&self) -> i32; }
struct NG1P12;
impl<TG1P12: Copy> TrG1P12 for Box<TG1P12> { fn get_g1p12(&self) -> i32 { 1 } }
impl TrG1P12 for NG1P12 { fn get_g1p12(&self) -> i32 { 2 } }
fn run_g1_p12() { let b = Box::new(NG1P12); println!("{}", b.get_g1p12()); }
// g1/p13
trait TrG1P13 { fn get_g1p13(&self) -> i32; }
struct NG1P13;
impl<TG1P13: TrG1P13> TrG1P13 for Box<TG1P13> { fn get_g1p13(&self) -> i32 { 10 + (**self).get_g1p13() } }
impl TrG1P13 for NG1P13 { fn get_g1p13(&self) -> i32 { 2 } }
fn run_g1_p13() { let b: Box<dyn TrG1P13> = Box::new(NG1P13); println!("{}", b.get_g1p13()); }
// g1/p14
trait TrG1P14 { fn get_g1p14(&self) -> i32; }
struct NG1P14;
impl<TG1P14: ?Sized + TrG1P14> TrG1P14 for Box<TG1P14> { fn get_g1p14(&self) -> i32 { 10 + (**self).get_g1p14() } }
impl TrG1P14 for NG1P14 { fn get_g1p14(&self) -> i32 { 2 } }
fn run_g1_p14() { let b: Box<dyn TrG1P14> = Box::new(NG1P14); println!("{}", b.get_g1p14()); }
// g1/p16
impl<TG1P16> Deref for WG1P16<TG1P16> { type Target = TG1P16; fn deref(&self) -> &TG1P16 { &self.0 } }
struct WG1P16<TG1P16>(TG1P16);
#[derive(Clone)]
struct NG1P16;
impl<TG1P16: Clone> WG1P16<TG1P16> { fn get_g1p16(&self) -> i32 { 1 } }
impl NG1P16 { fn get_g1p16(&self) -> i32 { 2 } }
fn run_g1_p16() { let w = WG1P16(NG1P16); println!("{}", w.get_g1p16()); }
// g1/p17
impl<TG1P17> Deref for WG1P17<TG1P17> { type Target = TG1P17; fn deref(&self) -> &TG1P17 { &self.0 } }
struct WG1P17<TG1P17>(TG1P17);
struct NG1P17;
impl<TG1P17: Default> WG1P17<TG1P17> { fn get_g1p17(&self) -> i32 { 1 } }
impl NG1P17 { fn get_g1p17(&self) -> i32 { 2 } }
fn run_g1_p17() { let w = WG1P17(NG1P17); println!("{}", w.get_g1p17()); }
// g1/p18
impl<TG1P18> Deref for WG1P18<TG1P18> { type Target = TG1P18; fn deref(&self) -> &TG1P18 { &self.0 } }
struct WG1P18<TG1P18>(TG1P18);
struct NG1P18;
impl<TG1P18: PartialEq> WG1P18<TG1P18> { fn get_g1p18(&self) -> i32 { 1 } }
impl NG1P18 { fn get_g1p18(&self) -> i32 { 2 } }
fn run_g1_p18() { let w = WG1P18(NG1P18); println!("{}", w.get_g1p18()); }
// g1/p19
struct WG1P19<TG1P19>(TG1P19);
struct NG1P19;
trait TrG1P19 { fn get_g1p19(&self) -> i32; }
impl<TG1P19: Clone> WG1P19<TG1P19> { fn get_g1p19(&self) -> i32 { 1 } }
impl<TG1P19> TrG1P19 for WG1P19<TG1P19> { fn get_g1p19(&self) -> i32 { 3 } }
fn run_g1_p19() { let w = WG1P19(NG1P19); println!("{}", w.get_g1p19()); }
// g1/p20
struct WG1P20<AG1P20, BG1P20>(AG1P20, BG1P20);
impl<AG1P20, BG1P20> Deref for WG1P20<AG1P20, BG1P20> { type Target = BG1P20; fn deref(&self) -> &BG1P20 { &self.1 } }
struct NG1P20;
impl<AG1P20: Clone, BG1P20> WG1P20<AG1P20, BG1P20> { fn get_g1p20(&self) -> i32 { 1 } }
impl NG1P20 { fn get_g1p20(&self) -> i32 { 2 } }
fn run_g1_p20() { let w = WG1P20(NG1P20, NG1P20); println!("{}", w.get_g1p20()); }
// g1/p21
impl<TG1P21> Deref for WG1P21<TG1P21> { type Target = TG1P21; fn deref(&self) -> &TG1P21 { &self.0 } }
struct WG1P21<TG1P21>(TG1P21);
struct NG1P21;
impl<TG1P21: Clone> WG1P21<TG1P21> { fn get_g1p21(&self) -> i32 { 1 } }
impl NG1P21 { fn get_g1p21(&self) -> i32 { 2 } }
fn run_g1_p21() { let w = WG1P21(NG1P21); let r = &w; println!("{}", r.get_g1p21()); }
// g1/p24
trait TrG1P24 { fn get_g1p24(&self) -> i32; }
struct NG1P24;
impl<TG1P24: Clone> TrG1P24 for Box<TG1P24> { fn get_g1p24(&self) -> i32 { 1 } }
impl TrG1P24 for NG1P24 { fn get_g1p24(&self) -> i32 { 2 } }
fn run_g1_p24() { let b: Box<dyn TrG1P24> = Box::new(NG1P24); println!("{}", b.get_g1p24()); }
// g1/p26
impl<TG1P26> Deref for WG1P26<TG1P26> { type Target = TG1P26; fn deref(&self) -> &TG1P26 { &self.0 } }
struct WG1P26<TG1P26>(TG1P26);
struct NG1P26;
impl<TG1P26: Clone> WG1P26<TG1P26> { fn get_g1p26(&self, k: i32) -> i32 { k } }
impl NG1P26 { fn get_g1p26(&self, k: i32) -> i32 { k * 2 } }
fn run_g1_p26() { let w = WG1P26(NG1P26); println!("{}", w.get_g1p26(4)); }
// g1/p27
impl<TG1P27> Deref for WG1P27<TG1P27> { type Target = TG1P27; fn deref(&self) -> &TG1P27 { &self.0 } }
struct WG1P27<TG1P27>(TG1P27);
struct NG1P27;
impl<TG1P27: Clone> WG1P27<TG1P27> { fn get_g1p27(&self) -> i32 { 1 } }
impl NG1P27 { fn get_g1p27(&self) -> &'static str { "n" } }
fn run_g1_p27() { let w = WG1P27(NG1P27); let s: &str = w.get_g1p27(); println!("{}", s); }
// g1/p28
trait TrG1P28 { fn get_g1p28(&self) -> i32; }
struct NG1P28;
impl<TG1P28: Clone> TrG1P28 for Arc<TG1P28> { fn get_g1p28(&self) -> i32 { 1 } }
impl TrG1P28 for NG1P28 { fn get_g1p28(&self) -> i32 { 2 } }
fn run_g1_p28() { let b = Arc::new(NG1P28); println!("{}", b.get_g1p28()); }
// g1/p29
trait TrG1P29 { fn get_g1p29(&self) -> i32; }
struct NG1P29;
impl<TG1P29: Clone> TrG1P29 for Box<TG1P29> { fn get_g1p29(&self) -> i32 { 1 } }
impl TrG1P29 for NG1P29 { fn get_g1p29(&self) -> i32 { 2 } }
fn show_g1p29(b: &Box<NG1P29>) -> i32 { b.get_g1p29() }
fn run_g1_p29() { let b = Box::new(NG1P29); println!("{}", show_g1p29(&b)); }
// g1/p30
impl<TG1P30> Deref for WG1P30<TG1P30> { type Target = TG1P30; fn deref(&self) -> &TG1P30 { &self.0 } }
struct WG1P30<TG1P30>(TG1P30);
struct NG1P30;
impl<TG1P30: Clone> WG1P30<TG1P30> { fn get_g1p30(&self) -> i32 { 1 } }
impl NG1P30 { fn get_g1p30(&self) -> i32 { 2 } }
fn run_g1_p30() { let v = vec![WG1P30(NG1P30), WG1P30(NG1P30)]; println!("{}", v[0].get_g1p30() + v[1].get_g1p30()); }
// g2/p01
trait TrG2P01 { fn get_g2p01(&self) -> i32; }
#[derive(Clone)] struct NG2P01;
impl<TG2P01: Clone> TrG2P01 for Box<TG2P01> { fn get_g2p01(&self) -> i32 { 1 } }
impl TrG2P01 for NG2P01 { fn get_g2p01(&self) -> i32 { 2 } }
fn run_g2_p01() { let b = Box::new(NG2P01); println!("{}", b.get_g2p01()); }
// g2/p03
trait TrG2P03 { fn get_g2p03(&self) -> i32; }
struct NG2P03;
impl<TG2P03: Clone> TrG2P03 for Box<TG2P03> { fn get_g2p03(&self) -> i32 { 1 } }
impl TrG2P03 for NG2P03 { fn get_g2p03(&self) -> i32 { 2 } }
fn run_g2_p03() { let b = Box::new(NG2P03); let r = &b; println!("{}", r.get_g2p03()); }
// g2/p04
trait TrG2P04 { fn get_g2p04(&self) -> i32; }
struct NG2P04;
impl<TG2P04: Clone> TrG2P04 for Box<TG2P04> { fn get_g2p04(&self) -> i32 { 1 } }
impl TrG2P04 for NG2P04 { fn get_g2p04(&self) -> i32 { 2 } }
fn run_g2_p04() { let b = Box::new(Box::new(NG2P04)); println!("{}", b.get_g2p04()); }
// g2/p05
trait TrG2P05 { fn get_g2p05(&self) -> i32; }
impl<TG2P05: ?Sized> TrG2P05 for Box<TG2P05> { fn get_g2p05(&self) -> i32 { 1 } }
trait DG2P05 { fn d_g2p05(&self) -> i32; }
struct NG2P05;
impl DG2P05 for NG2P05 { fn d_g2p05(&self) -> i32 { 5 } }
fn run_g2_p05() { let b: Box<dyn DG2P05> = Box::new(NG2P05); println!("{} {}", b.get_g2p05(), b.d_g2p05()); }
// g2/p06
trait TrG2P06 { fn get_g2p06(&self) -> i32; }
impl<TG2P06: TrG2P06 + ?Sized> TrG2P06 for Box<TG2P06> { fn get_g2p06(&self) -> i32 { 10 + (**self).get_g2p06() } }
struct NG2P06;
impl TrG2P06 for NG2P06 { fn get_g2p06(&self) -> i32 { 2 } }
fn run_g2_p06() { let b: Box<dyn TrG2P06> = Box::new(NG2P06); println!("{}", b.get_g2p06()); }
// g2/p08
trait TrG2P08 { fn get_g2p08(&mut self) -> i32; }
struct NG2P08;
impl<TG2P08: Clone> TrG2P08 for Box<TG2P08> { fn get_g2p08(&mut self) -> i32 { 1 } }
impl TrG2P08 for NG2P08 { fn get_g2p08(&mut self) -> i32 { 2 } }
fn run_g2_p08() { let mut b = Box::new(NG2P08); println!("{}", b.get_g2p08()); }
// g2/p09
trait TrG2P09 { fn get_g2p09(&self) -> i32; }
struct NG2P09;
impl<TG2P09: Clone> TrG2P09 for Box<TG2P09> { fn get_g2p09(&self) -> i32 { 1 } }
impl TrG2P09 for NG2P09 { fn get_g2p09(&self) -> i32 { 2 } }
fn f_g2p09<TG2P09: TrG2P09>(b: Box<TG2P09>) -> i32 { b.get_g2p09() }
fn run_g2_p09() { println!("{}", f_g2p09(Box::new(NG2P09))); }
// g2/p10
trait TrG2P10 { fn get_g2p10(&self) -> i32 { 1 } }
struct NG2P10;
impl<TG2P10: Clone> TrG2P10 for Box<TG2P10> {}
impl TrG2P10 for NG2P10 { fn get_g2p10(&self) -> i32 { 2 } }
fn run_g2_p10() { let b = Box::new(NG2P10); println!("{}", b.get_g2p10()); }
// g2/p11
trait AG2P11 { fn get_g2p11(&self) -> i32; }
trait BG2P11 { fn get_g2p11(&self) -> i32; }
struct WG2P11<TG2P11>(TG2P11);
struct NG2P11;
impl<TG2P11: Clone> AG2P11 for WG2P11<TG2P11> { fn get_g2p11(&self) -> i32 { 1 } }
impl<TG2P11> BG2P11 for WG2P11<TG2P11> { fn get_g2p11(&self) -> i32 { 2 } }
fn run_g2_p11() { let w = WG2P11(NG2P11); println!("{}", w.get_g2p11()); }
// g2/p13
trait TrG2P13 { fn get_g2p13(&self) -> i32; }
struct NG2P13;
impl<TG2P13: Copy> TrG2P13 for Rc<TG2P13> { fn get_g2p13(&self) -> i32 { 1 } }
impl TrG2P13 for NG2P13 { fn get_g2p13(&self) -> i32 { 2 } }
fn run_g2_p13() { let b = Rc::new(NG2P13); println!("{}", b.get_g2p13()); }
// g2/p14
trait TrG2P14 { fn get_g2p14(&self) -> i32; }
#[derive(Clone, Copy)] struct NG2P14;
impl<TG2P14: Copy> TrG2P14 for Box<TG2P14> { fn get_g2p14(&self) -> i32 { 1 } }
impl TrG2P14 for NG2P14 { fn get_g2p14(&self) -> i32 { 2 } }
fn run_g2_p14() { let b = Box::new(NG2P14); println!("{}", b.get_g2p14()); }
// g2/p15
trait TrG2P15 { fn get_g2p15(&self) -> i32; }
struct NG2P15;
impl<TG2P15> TrG2P15 for Box<TG2P15> where TG2P15: Clone { fn get_g2p15(&self) -> i32 { 1 } }
impl TrG2P15 for NG2P15 { fn get_g2p15(&self) -> i32 { 2 } }
fn run_g2_p15() { let b = Box::new(NG2P15); println!("{}", b.get_g2p15()); }
// g2/p16
trait TrG2P16 { fn get_g2p16(&self) -> i32; }
trait MarkG2P16 {}
struct NG2P16; struct MG2P16;
impl MarkG2P16 for MG2P16 {}
impl<TG2P16: MarkG2P16> TrG2P16 for Box<TG2P16> { fn get_g2p16(&self) -> i32 { 1 } }
impl TrG2P16 for NG2P16 { fn get_g2p16(&self) -> i32 { 2 } }
impl TrG2P16 for MG2P16 { fn get_g2p16(&self) -> i32 { 3 } }
fn run_g2_p16() { println!("{} {}", Box::new(NG2P16).get_g2p16(), Box::new(MG2P16).get_g2p16()); }
// g2/p17
trait TrG2P17 { fn get_g2p17(&self) -> i32; }
struct NG2P17;
impl<TG2P17: Clone> TrG2P17 for Box<TG2P17> { fn get_g2p17(&self) -> i32 { 1 } }
impl TrG2P17 for NG2P17 { fn get_g2p17(&self) -> i32 { 2 } }
fn run_g2_p17() { let v = vec![Box::new(NG2P17)]; println!("{}", v[0].get_g2p17()); }
// g2/p18
trait TrG2P18 { fn get_g2p18(self) -> i32; }
struct NG2P18;
impl<TG2P18: Clone> TrG2P18 for Box<TG2P18> { fn get_g2p18(self) -> i32 { 1 } }
impl TrG2P18 for &NG2P18 { fn get_g2p18(self) -> i32 { 2 } }
fn run_g2_p18() { let b = Box::new(NG2P18); println!("{}", (&*b).get_g2p18()); }
// g2/p19
trait TrG2P19 { fn get_g2p19(&self) -> i32; }
struct NG2P19;
impl<TG2P19: Clone> TrG2P19 for Box<TG2P19> { fn get_g2p19(&self) -> i32 { 1 } }
impl TrG2P19 for NG2P19 { fn get_g2p19(&self) -> i32 { 2 } }
struct SG2P19 { b: Box<NG2P19> }
fn run_g2_p19() { let s = SG2P19 { b: Box::new(NG2P19) }; println!("{}", s.b.get_g2p19()); }
// g2/p20
trait TrG2P20 { fn get_g2p20(&self) -> i32; }
struct NG2P20;
impl<TG2P20: Clone> TrG2P20 for Box<TG2P20> { fn get_g2p20(&self) -> i32 { 1 } }
impl TrG2P20 for NG2P20 { fn get_g2p20(&self) -> i32 { 2 } }
fn mk_g2p20() -> Box<NG2P20> { Box::new(NG2P20) }
fn run_g2_p20() { println!("{}", mk_g2p20().get_g2p20()); }
// g2/p21
trait TrG2P21 { fn get_g2p21(&self) -> String; }
impl<TG2P21: std::fmt::Debug> TrG2P21 for Box<TG2P21> { fn get_g2p21(&self) -> String { format!("{:?}", self) } }
struct NG2P21;
impl TrG2P21 for NG2P21 { fn get_g2p21(&self) -> String { "n".to_string() } }
fn run_g2_p21() { let b = Box::new(NG2P21); println!("{}", b.get_g2p21()); let c = Box::new(3); println!("{}", c.get_g2p21()); }
// g2/p22
trait TrG2P22 { fn get_g2p22(&self) -> i32; }
struct NG2P22;
impl<TG2P22: PartialEq> TrG2P22 for Box<TG2P22> { fn get_g2p22(&self) -> i32 { 1 } }
impl TrG2P22 for NG2P22 { fn get_g2p22(&self) -> i32 { 2 } }
fn run_g2_p22() { let b = Box::new(NG2P22); println!("{} {}", b.get_g2p22(), Box::new(5u8).get_g2p22()); }
// g2/p24
trait TrG2P24<X> { fn get_g2p24(&self) -> X; }
struct NG2P24;
impl<TG2P24: Clone> TrG2P24<i32> for Box<TG2P24> { fn get_g2p24(&self) -> i32 { 1 } }
impl TrG2P24<i32> for NG2P24 { fn get_g2p24(&self) -> i32 { 2 } }
fn run_g2_p24() { let b = Box::new(NG2P24); let x: i32 = b.get_g2p24(); println!("{}", x); }
// g3/p02
trait TrG3P02 { fn m_g3p02(&self) -> u32; }
impl TrG3P02 for i64 { fn m_g3p02(&self) -> u32 { 1 } }
struct WG3P02<TG3P02>(TG3P02);
impl<TG3P02: TrG3P02> WG3P02<TG3P02> { fn m_g3p02(&self) -> u32 { self.0.m_g3p02() + 10 } }
fn run_g3_p02() { println!("{}", WG3P02(3).m_g3p02()); }
// g3/p05
struct NG3P05;
impl NG3P05 { fn get_g3p05(&self) -> i32 { 2 } }
struct WG3P05<TG3P05>(TG3P05, NG3P05);
impl<TG3P05: Clone> WG3P05<TG3P05> { fn get_g3p05(&self) -> i32 { 1 } }
impl<TG3P05> Deref for WG3P05<TG3P05> { type Target = NG3P05; fn deref(&self) -> &NG3P05 { &self.1 } }
struct MG3P05;
fn run_g3_p05() { let w = WG3P05(MG3P05, NG3P05); println!("{}", w.get_g3p05()); let v = WG3P05(5u8, NG3P05); println!("{}", v.get_g3p05()); }
// g3/p07
trait TrG3P07 { fn get_g3p07(&self) -> i32; }
struct NG3P07;
impl<TG3P07: Clone> TrG3P07 for Box<TG3P07> { fn get_g3p07(&self) -> i32 { 1 } }
impl TrG3P07 for NG3P07 { fn get_g3p07(&self) -> i32 { 2 } }
fn run_g3_p07() { let b: Box<NG3P07> = Box::new(NG3P07); let f_g3p07 = |x: &Box<NG3P07>| x.get_g3p07(); println!("{}", f_g3p07(&b)); }
// g3/p08
trait TrG3P08 { fn get_g3p08(&self) -> i32; }
struct NG3P08;
impl<TG3P08: Clone> TrG3P08 for Box<TG3P08> { fn get_g3p08(&self) -> i32 { 1 } }
impl TrG3P08 for NG3P08 { fn get_g3p08(&self) -> i32 { 2 } }
fn run_g3_p08() { let v: Vec<Box<NG3P08>> = vec![Box::new(NG3P08), Box::new(NG3P08)]; let s: i32 = v.iter().map(|b| b.get_g3p08()).sum(); println!("{}", s); }
// g3/p10
trait TrG3P10 { fn get_g3p10(&self) -> i32; }
#[derive(Clone)] struct NG3P10;
impl<TG3P10: Clone> TrG3P10 for Option<TG3P10> { fn get_g3p10(&self) -> i32 { 1 } }
fn run_g3_p10() { let o = Some(NG3P10); println!("{}", o.get_g3p10()); }
// g3/p12
trait TrG3P12 { fn get_g3p12(self) -> i32; }
struct NG3P12;
impl<TG3P12: Clone> TrG3P12 for Box<TG3P12> { fn get_g3p12(self) -> i32 { 1 } }
impl TrG3P12 for NG3P12 { fn get_g3p12(self) -> i32 { 2 } }
fn run_g3_p12() { let b = Box::new(NG3P12); println!("{}", b.get_g3p12()); }
// g3/p13
trait TrG3P13 { fn show_g3p13(&self) -> String; }
impl<TG3P13: Display> TrG3P13 for Box<TG3P13> { fn show_g3p13(&self) -> String { format!("[{}]", self) } }
struct NG3P13;
impl TrG3P13 for NG3P13 { fn show_g3p13(&self) -> String { "n".into() } }
fn run_g3_p13() { println!("{} {}", Box::new(NG3P13).show_g3p13(), Box::new(7).show_g3p13()); }
fn main() {
    run_g1_p01();
    run_g1_p02();
    run_g1_p03();
    run_g1_p04();
    run_g1_p05();
    run_g1_p06();
    run_g1_p07();
    run_g1_p09();
    run_g1_p10();
    run_g1_p11();
    run_g1_p12();
    run_g1_p13();
    run_g1_p14();
    run_g1_p16();
    run_g1_p17();
    run_g1_p18();
    run_g1_p19();
    run_g1_p20();
    run_g1_p21();
    run_g1_p24();
    run_g1_p26();
    run_g1_p27();
    run_g1_p28();
    run_g1_p29();
    run_g1_p30();
    run_g2_p01();
    run_g2_p03();
    run_g2_p04();
    run_g2_p05();
    run_g2_p06();
    run_g2_p08();
    run_g2_p09();
    run_g2_p10();
    run_g2_p11();
    run_g2_p13();
    run_g2_p14();
    run_g2_p15();
    run_g2_p16();
    run_g2_p17();
    run_g2_p18();
    run_g2_p19();
    run_g2_p20();
    run_g2_p21();
    run_g2_p22();
    run_g2_p24();
    run_g3_p02();
    run_g3_p05();
    run_g3_p07();
    run_g3_p08();
    run_g3_p10();
    run_g3_p12();
    run_g3_p13();
}
