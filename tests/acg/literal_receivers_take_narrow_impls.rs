#![allow(dead_code, unused)]
use std::io::Read;
// g1/p01
trait MG1P01 { fn m_g1p01(&self) -> u32; }
impl MG1P01 for u8 { fn m_g1p01(&self) -> u32 { *self as u32 + 1 } }
fn run_g1_p01() { let x = 5; println!("{}", x.m_g1p01()); }
// g1/p02
trait MG1P02 { fn m_g1p02(&self) -> usize; }
impl MG1P02 for [u8; 2] { fn m_g1p02(&self) -> usize { self.len() } }
fn run_g1_p02() { let v = [1, 2]; println!("{}", v.m_g1p02()); }
// g1/p03
trait MG1P03 { fn m_g1p03(&self) -> usize; }
impl MG1P03 for [u32] { fn m_g1p03(&self) -> usize { self.len() } }
fn run_g1_p03() { let v = vec![1, 2, 3]; println!("{}", v.m_g1p03()); }
// g1/p04
trait MG1P04 { fn m_g1p04(&self) -> usize; }
impl MG1P04 for Vec<u8> { fn m_g1p04(&self) -> usize { self.len() } }
fn run_g1_p04() { let v = vec![1, 2, 3]; println!("{}", v.m_g1p04()); }
// g1/p05
trait MG1P05 { fn m_g1p05(self) -> u32; }
impl<I: Iterator<Item = u8>> MG1P05 for I { fn m_g1p05(self) -> u32 { self.map(|d| d as u32).sum() } }
fn run_g1_p05() { let xs = vec![1, 2, 3]; println!("{}", xs.into_iter().m_g1p05()); }
// g1/p06
trait MG1P06 { fn m_g1p06(&mut self) -> usize; }
impl<'a> MG1P06 for &'a mut [u8] { fn m_g1p06(&mut self) -> usize { self.len() } }
fn run_g1_p06() { let mut b = [0; 4]; let mut w: &mut [_] = &mut b; println!("{}", w.m_g1p06()); }
// g1/p07
trait MG1P07 { fn m_g1p07(&self) -> usize { 3 } }
impl MG1P07 for [u32; 0] {}
fn run_g1_p07() { let p = [0; 0]; println!("{}", p.m_g1p07()); }
// g1/p08
trait MG1P08 { fn m_g1p08(&self) -> u32; }
impl MG1P08 for (u8, u16) { fn m_g1p08(&self) -> u32 { self.0 as u32 + self.1 as u32 } }
fn run_g1_p08() { let t = (1, 2); println!("{}", t.m_g1p08()); }
// g1/p09
trait MG1P09 { fn m_g1p09(&self) -> u32; }
impl MG1P09 for Option<u64> { fn m_g1p09(&self) -> u32 { 7 } }
fn run_g1_p09() { let o = Some(4); println!("{}", o.m_g1p09()); }
// g1/p10
struct WG1P10<T>(T);
trait MG1P10 { fn m_g1p10(&self) -> u32; }
impl MG1P10 for WG1P10<u16> { fn m_g1p10(&self) -> u32 { self.0 as u32 } }
fn run_g1_p10() { let w = WG1P10(9); println!("{}", w.m_g1p10()); }
// g1/p12
trait MG1P12 { fn m_g1p12(&self) -> u32; }
impl MG1P12 for u8 { fn m_g1p12(&self) -> u32 { 1 } }
impl MG1P12 for i32 { fn m_g1p12(&self) -> u32 { 2 } }
fn run_g1_p12() { let x = 5; println!("{}", x.m_g1p12()); }
// g1/p13
trait MG1P13 { fn m_g1p13(&self) -> u32; }
impl MG1P13 for f32 { fn m_g1p13(&self) -> u32 { 1 } }
fn run_g1_p13() { let x = 2.5; println!("{}", x.m_g1p13()); }
// g1/p14
trait MG1P14 { fn m_g1p14(&self) -> u32; }
impl MG1P14 for u8 { fn m_g1p14(&self) -> u32 { 1 } }
fn run_g1_p14() { println!("{}", 5.m_g1p14()); }
// g1/p15
trait MG1P15 { fn m_g1p15(&self) -> u32; }
impl MG1P15 for &[u8] { fn m_g1p15(&self) -> u32 { self.len() as u32 } }
fn run_g1_p15() { let v = [1, 2]; let s: &[_] = &v; println!("{}", s.m_g1p15()); }
// g1/p16
trait MG1P16 { fn m_g1p16(self) -> u32; }
impl MG1P16 for u8 { fn m_g1p16(self) -> u32 { self as u32 * 2 } }
fn run_g1_p16() { let x = 21; let y = x; println!("{} {}", x.m_g1p16(), y); }
// g1/p17
trait MG1P17 { fn m_g1p17(&self) -> u32; }
impl MG1P17 for [u8] { fn m_g1p17(&self) -> u32 { self.len() as u32 } }
fn run_g1_p17() { let v = [1, 2, 3]; println!("{}", v[..].m_g1p17()); }
// g2/p01
trait MG2P01 { fn m_g2p01(&self) -> usize; }
impl MG2P01 for [u32; 0] { fn m_g2p01(&self) -> usize { 3 } }
fn run_g2_p01() { let p = [0; 0]; println!("{}", p.m_g2p01()); }
// g2/p02
trait MG2P02 { fn m_g2p02(&self) -> usize { 3 } }
impl MG2P02 for [u32; 2] {}
fn run_g2_p02() { let p = [0; 2]; println!("{}", p.m_g2p02()); }
// g2/p03
trait MG2P03 { fn m_g2p03(&self) -> usize { 3 } }
impl MG2P03 for [u8; 2] {}
fn run_g2_p03() { let p = [1, 2]; println!("{}", p.m_g2p03()); }
// g2/p04
trait MG2P04 { fn m_g2p04(&self) -> usize { 3 } }
impl MG2P04 for [u8] {}
fn run_g2_p04() { let p = [1, 2]; println!("{}", p.m_g2p04()); }
// g2/p05
trait MG2P05 { fn m_g2p05(&self) -> usize; }
impl MG2P05 for [u8] { fn m_g2p05(&self) -> usize { self.len() } }
fn run_g2_p05() { let p = [1, 2]; println!("{}", p.m_g2p05()); }
// g2/p06
trait MG2P06 { fn m_g2p06(&self) -> u32; }
impl MG2P06 for [u16] { fn m_g2p06(&self) -> u32 { self.iter().map(|&x| x as u32).sum() } }
fn run_g2_p06() { let v = vec![300, 2]; println!("{}", v.m_g2p06()); }
// g2/p07
trait MG2P07 { fn m_g2p07(&self) -> u32; }
impl MG2P07 for [u16] { fn m_g2p07(&self) -> u32 { self.len() as u32 } }
fn run_g2_p07() { let v = vec![1, 2]; let r = &v; println!("{}", r.m_g2p07()); }
// g2/p08
trait MG2P08 { fn m_g2p08(&self) -> u32; }
impl MG2P08 for &[u8] { fn m_g2p08(&self) -> u32 { self.len() as u32 } }
fn run_g2_p08() { let a = [1, 2, 3]; let s = &a[..]; println!("{}", s.m_g2p08()); }
// g2/p09
trait MG2P09 { fn m_g2p09(self) -> u32; }
impl MG2P09 for &[u8] { fn m_g2p09(self) -> u32 { self.len() as u32 } }
fn run_g2_p09() { let a = [1, 2, 3]; let s: &[_] = &a; println!("{}", s.m_g2p09()); }
// g2/p10
trait MG2P10 { fn m_g2p10(&mut self) -> usize; }
impl MG2P10 for [u8] { fn m_g2p10(&mut self) -> usize { self[0] = 9; self.len() } }
fn run_g2_p10() { let mut b = [0; 4]; let w: &mut [_] = &mut b; println!("{}", w.m_g2p10()); }
// g2/p11
trait MG2P11 { fn m_g2p11(&self) -> u32; }
impl MG2P11 for f32 { fn m_g2p11(&self) -> u32 { 1 } }
fn run_g2_p11() { println!("{}", 2.5.m_g2p11()); }
// g2/p12
trait MG2P12 { fn m_g2p12(&self) -> u32; }
impl MG2P12 for f32 { fn m_g2p12(&self) -> u32 { (*self * 2.0) as u32 } }
fn run_g2_p12() { let x = 1.5; let y = x; println!("{} {}", x.m_g2p12(), y); }
// g2/p13
trait MG2P13 { fn m_g2p13(&self) -> u32 { 4 } }
impl MG2P13 for f32 {}
fn run_g2_p13() { let x = 1.5; println!("{}", x.m_g2p13()); }
// g2/p14
trait MG2P14 { fn m_g2p14(&self) -> u32; }
impl MG2P14 for f32 { fn m_g2p14(&self) -> u32 { 1 } }
impl MG2P14 for f64 { fn m_g2p14(&self) -> u32 { 2 } }
fn run_g2_p14() { let x = 1.5; println!("{}", x.m_g2p14()); }
// g2/p15
trait MG2P15 { fn m_g2p15(&self) -> u32; }
impl MG2P15 for [f32] { fn m_g2p15(&self) -> u32 { self.len() as u32 } }
fn run_g2_p15() { let v = vec![1.0, 2.0]; println!("{}", v.m_g2p15()); }
// g2/p16
trait MG2P16 { fn m_g2p16(&self) -> u32; }
impl MG2P16 for [f32; 2] { fn m_g2p16(&self) -> u32 { (self[0] + self[1]) as u32 } }
fn run_g2_p16() { let v = [1.5, 2.5]; println!("{}", v.m_g2p16()); }
// g2/p17
trait MG2P17 { fn m_g2p17(&self) -> usize; }
impl MG2P17 for [u32] { fn m_g2p17(&self) -> usize { self.len() } }
fn run_g2_p17() { let v = vec![1, 2, 3]; let n = v.m_g2p17(); let w: Vec<u32> = v; println!("{} {}", n, w.len()); }
// g2/p18
trait MG2P18 { fn m_g2p18(&self) -> usize; }
impl MG2P18 for [u32] { fn m_g2p18(&self) -> usize { self.len() } }
impl MG2P18 for [u8] { fn m_g2p18(&self) -> usize { self.len() + 10 } }
fn run_g2_p18() { let v: Vec<u8> = vec![1, 2, 3]; println!("{}", v.m_g2p18()); }
// g2/p19
trait MG2P19 { fn m_g2p19(&self) -> usize; }
impl MG2P19 for Vec<u32> { fn m_g2p19(&self) -> usize { self.len() } }
impl MG2P19 for [u8] { fn m_g2p19(&self) -> usize { self.len() + 10 } }
fn run_g2_p19() { let v = vec![1, 2, 3]; println!("{}", v.m_g2p19()); }
// g2/p20
trait MG2P20 { fn m_g2p20(&self) -> usize; }
impl MG2P20 for [u8; 3] { fn m_g2p20(&self) -> usize { 3 } }
impl MG2P20 for [u16] { fn m_g2p20(&self) -> usize { 10 } }
fn run_g2_p20() { let a = [1, 2, 3]; println!("{}", a.m_g2p20()); }
// g2/p21
trait MG2P21 { fn m_g2p21(&self) -> usize; }
impl MG2P21 for [u32] { fn m_g2p21(&self) -> usize { self.len() } }
fn run_g2_p21() { let v = vec![1, 2, 3]; let s = &v[..]; println!("{}", s.m_g2p21()); }
// g2/p24
trait MG2P24 { fn m_g2p24(&self) -> usize; }
impl<const NG2P24: usize> MG2P24 for [u8; NG2P24] { fn m_g2p24(&self) -> usize { NG2P24 } }
fn run_g2_p24() { let a = [1, 2, 3]; println!("{}", a.m_g2p24()); }
// g3/p01
trait MG3P01 { fn m_g3p01(&self) -> u32; }
impl MG3P01 for [u8] { fn m_g3p01(&self) -> u32 { 1 } }
impl MG3P01 for [i32] { fn m_g3p01(&self) -> u32 { 2 } }
fn run_g3_p01() { println!("{}", [1, 2].m_g3p01()); }
// g3/p02
trait MG3P02 { fn m_g3p02(&self) -> u32; }
impl MG3P02 for f32 { fn m_g3p02(&self) -> u32 { 1 } }
impl MG3P02 for f64 { fn m_g3p02(&self) -> u32 { 2 } }
fn run_g3_p02() { let x = 1.5; println!("{}", x.m_g3p02()); }
// g3/p04
trait MG3P04 { fn m_g3p04(&self) -> u32; }
impl MG3P04 for f32 { fn m_g3p04(&self) -> u32 { (*self * 2.0) as u32 } }
fn run_g3_p04() { let x = 2.5; println!("{}", x.m_g3p04()); println!("{}", x / 2.0); }
// g3/p06
trait MG3P06 { fn m_g3p06(&self) -> usize; }
impl<T> MG3P06 for [T] { fn m_g3p06(&self) -> usize { self.len() } }
fn run_g3_p06() { let v = vec![1, 2, 3]; println!("{}", v.m_g3p06()); println!("{}", v[0] + 1); }
// g3/p07
trait MG3P07 { fn m_g3p07(&self) -> usize; }
impl MG3P07 for [u8] { fn m_g3p07(&self) -> usize { self.len() } }
fn run_g3_p07() { let a = [1, 2, 3]; println!("{}", a.m_g3p07()); println!("{}", a[0] + 250); }
// g3/p08
trait MG3P08 { fn m_g3p08(self) -> usize; }
impl MG3P08 for &[u8] { fn m_g3p08(self) -> usize { self.len() } }
fn run_g3_p08() { let a = [1, 2, 3]; println!("{}", (&a[..]).m_g3p08()); }
// g3/p10
trait MG3P10 { fn m_g3p10(&mut self) -> usize; }
impl MG3P10 for [u8] { fn m_g3p10(&mut self) -> usize { self[0] = 9; self.len() } }
fn run_g3_p10() { let mut a = [1, 2]; println!("{}", a.m_g3p10()); println!("{:?}", a); }
// g3/p11
trait MG3P11 { fn m_g3p11(&self) -> usize; }
impl<'a> MG3P11 for &'a mut [u8] { fn m_g3p11(&self) -> usize { self.len() + self[1] as usize } }
fn run_g3_p11() { let mut b = [0, 5]; let w = &mut b[..]; println!("{}", w.m_g3p11()); }
// g3/p12
trait MG3P12 { fn m_g3p12(&mut self) -> usize; }
impl<'a> MG3P12 for &'a mut [u8] { fn m_g3p12(&mut self) -> usize { self[0] = 4; self.len() } }
fn run_g3_p12() { let mut b = [0u8, 5]; let mut w: &mut [u8] = &mut b; println!("{}", w.m_g3p12()); println!("{:?}", b); }
// g3/p15
trait MG3P15 { fn m_g3p15(&self) -> u32; }
impl MG3P15 for Vec<u8> { fn m_g3p15(&self) -> u32 { 1 } }
impl MG3P15 for Vec<i32> { fn m_g3p15(&self) -> u32 { 2 } }
fn run_g3_p15() { let v = vec![1]; println!("{}", v.m_g3p15()); }
// g3/p17
trait MG3P17 { fn m_g3p17(&self) -> u32; }
struct WG3P17<T>(T);
impl MG3P17 for WG3P17<u8> { fn m_g3p17(&self) -> u32 { 1 } }
impl MG3P17 for WG3P17<u16> { fn m_g3p17(&self) -> u32 { 2 } }
fn run_g3_p17() { let v = WG3P17(1); println!("{}", v.m_g3p17()); let _x: u16 = v.0; }
// g3/p18
fn run_g3_p18() { let mut c = std::io::Cursor::new(vec![1u8, 2, 3]); let mut b = [0; 2]; let n = c.read(&mut b).unwrap(); println!("{} {:?}", n, b); }
// g3/p19
trait MG3P19 { fn m_g3p19(&self) -> u32; }
impl MG3P19 for f64 { fn m_g3p19(&self) -> u32 { 3 } }
fn run_g3_p19() { println!("{}", 2.0.m_g3p19()); let x = 1.0; println!("{}", x.m_g3p19()); }
// g3/p21
trait MG3P21 { fn m_g3p21(&self) -> usize; }
impl MG3P21 for [f32] { fn m_g3p21(&self) -> usize { self.len() } }
fn run_g3_p21() { let a = [1.0, 2.0]; println!("{}", a.m_g3p21()); let s: f32 = a[0]; println!("{}", s); }
fn main() {
    run_g1_p01();
    run_g1_p02();
    run_g1_p03();
    run_g1_p04();
    run_g1_p05();
    run_g1_p06();
    run_g1_p07();
    run_g1_p08();
    run_g1_p09();
    run_g1_p10();
    run_g1_p12();
    run_g1_p13();
    run_g1_p14();
    run_g1_p15();
    run_g1_p16();
    run_g1_p17();
    run_g2_p01();
    run_g2_p02();
    run_g2_p03();
    run_g2_p04();
    run_g2_p05();
    run_g2_p06();
    run_g2_p07();
    run_g2_p08();
    run_g2_p09();
    run_g2_p10();
    run_g2_p11();
    run_g2_p12();
    run_g2_p13();
    run_g2_p14();
    run_g2_p15();
    run_g2_p16();
    run_g2_p17();
    run_g2_p18();
    run_g2_p19();
    run_g2_p20();
    run_g2_p21();
    run_g2_p24();
    run_g3_p01();
    run_g3_p02();
    run_g3_p04();
    run_g3_p06();
    run_g3_p07();
    run_g3_p08();
    run_g3_p10();
    run_g3_p11();
    run_g3_p12();
    run_g3_p15();
    run_g3_p17();
    run_g3_p18();
    run_g3_p19();
    run_g3_p21();
}
