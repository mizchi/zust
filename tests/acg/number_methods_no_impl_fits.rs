#![allow(dead_code, unused)]
// a/p14
fn run_a_p14() { println!("{}", 3i32.overflowing_abs().0); }
// a/p16
fn run_a_p16() { println!("{}", (-3i128).abs()); }
// a/p18
fn run_a_p18() { println!("{}", i32::is_positive(4)); }
// b/p08
trait MBP08 { fn m_bp08(&self) -> u32; } impl MBP08 for [u8] { fn m_bp08(&self) -> u32 { 1 } } impl MBP08 for [u16] { fn m_bp08(&self) -> u32 { 2 } }
fn run_b_p08() { let a = [1, 2]; println!("{}", a.m_bp08()); let _b: [u16; 2] = a; }
// b/p09
trait MBP09 { fn m_bp09(&self) -> u32; } impl MBP09 for [u8] { fn m_bp09(&self) -> u32 { 1 } } impl MBP09 for [u16] { fn m_bp09(&self) -> u32 { 2 } }
fn run_b_p09() { let a = [1u16, 2]; println!("{}", a.m_bp09()); }
// b/p10
trait MBP10 { fn m_bp10(&self) -> u32; } impl MBP10 for [u8] { fn m_bp10(&self) -> u32 { 1 } } impl MBP10 for [u16] { fn m_bp10(&self) -> u32 { 2 } }
fn run_b_p10() { let v = vec![1u8, 2]; println!("{}", v.m_bp10()); }
// b/q2
trait MBQ2 { fn m_bq2(&self) -> u32; } impl MBQ2 for [u8] { fn m_bq2(&self) -> u32 { 1 } } impl MBQ2 for [u16] { fn m_bq2(&self) -> u32 { 2 } }
fn run_b_q2() { let a = [1, 2]; println!("{}", a.m_bq2()); let _c: u16 = a[0]; }
// b/q3
trait MBQ3 { fn m_bq3(&self) -> u32; } impl MBQ3 for [u8] { fn m_bq3(&self) -> u32 { 1 } } impl MBQ3 for [u16] { fn m_bq3(&self) -> u32 { 2 } }
fn run_b_q3() { let a = [1, 2]; println!("{}", a.m_bq3()); let _c: u8 = a[0]; }
// n/p03
fn run_n_p03() { let x = 5; let y: u32 = x; println!("{} {}", x.pow(2), y); }
// n/p07
fn run_n_p07() { println!("{}", 1.max(2)); }
// n/p08
fn run_n_p08() { println!("{}", 5.clone()); }
// n/p09
fn run_n_p09() { println!("{}", 5.to_string()); }
// n/p10
fn run_n_p10() { let v: Vec<u32> = vec![1]; println!("{}", v.iter().map(|x| x.pow(2)).sum::<u32>()); }
// n/p12
fn run_n_p12() { let _ = (0..10u32).filter(|&v| v.pow(2) > 0).count(); }
// n/p13
fn f_np13(x: u8) -> u8 { x } fn run_n_p13() { let x = 5; f_np13(x); println!("{}", x.count_ones()); }
// n/p16
fn run_n_p16() { println!("{}", 2.0f32.sqrt()); }
// n/p18
fn run_n_p18() { let a: [u8; 3] = [1, 2, 3]; println!("{}", a[0].pow(2)); }
// n/p21
fn run_n_p21() { println!("{}", 3.partial_cmp(&4).is_some()); }
// n/p27
fn run_n_p27() { let s: i64 = (1..4).sum(); println!("{}", s.pow(2)); }
// m/p01
fn f_mp01(v: &[u32]) -> u32 { let mut s = 0; for x in v { s += x.pow(2); } s } fn run_m_p01() { println!("{}", f_mp01(&[1, 2])); }
// m/p02
fn run_m_p02() { let x = 5; let y = x + 1u32; println!("{} {}", x.pow(2), y); }
// m/p03
fn run_m_p03() { let mut x = 0; x += 1u8; println!("{}", x.pow(2)); }
// m/p04
fn run_m_p04() { let x = 5; let v: Vec<u16> = vec![x]; println!("{} {}", x.pow(2), v.len()); }
// m/p05
struct SMP05 { a: u8 } fn run_m_p05() { let s = SMP05 { a: 5 }; println!("{}", s.a.pow(2)); }
// m/p06
fn run_m_p06() { let x = 5 as u8; println!("{}", x.pow(2)); }
// m/p07
fn run_m_p07() { let x = 5; let b = x == 3u64; println!("{} {}", x.pow(2), b); }
// m/p08
fn run_m_p08() { let f_mp08 = |x: u32| x; let y = 5; f_mp08(y); println!("{}", y.pow(2)); }
// m/p10
fn g_mp10<T>(t: T) -> T { t } fn run_m_p10() { let x = g_mp10(5u8); println!("{}", x.pow(2)); }
// m/p11
fn run_m_p11() { let x = [1u8, 2]; println!("{:?}", x.iter().map(|v| v.pow(2)).collect::<Vec<_>>()); }
// m/p13
fn run_m_p13() { let x: Option<u8> = Some(5); println!("{:?}", x.map(|v| v.pow(2))); }
// m/p14
fn run_m_p14() { let n_mp14 = "5".parse().unwrap(); let _: u32 = n_mp14; println!("{}", n_mp14.pow(2)); }
// m/p20
fn run_m_p20() { println!("{}", (1..10u32).map(|x| x.pow(2)).sum::<u32>()); }
// m/p21
fn run_m_p21() { let v = vec![1u8]; let x = v[0]; println!("{}", x.pow(2)); }
// m/p22
fn run_m_p22() { let s: u32 = [1, 2].iter().sum(); println!("{}", s.pow(2)); }
// m/p23
fn run_m_p23() { let mut x = 0; for i in 0..10u8 { x = i; } println!("{}", x.pow(2)); }
// m/p26
fn run_m_p26() { let x = 2.0_f64; println!("{}", x.sqrt()); }
// m/p27
fn run_m_p27() { let x = 2.0; let y: f64 = x * 2.0; println!("{} {}", x.sqrt(), y); }
// m/p29
fn run_m_p29() { let x = 3; let a = [0u8; 4]; println!("{} {}", a[x], x.pow(2)); }
// m/p30
fn run_m_p30() { let x = 3; let v = vec![0u8; x]; println!("{} {}", v.len(), x.pow(2)); }
// m/p31
fn take(x: &u64) {} fn run_m_p31() { let x = 3; take(&x); println!("{}", x.pow(2)); }
// m/p32
fn run_m_p32() { let x = 3; let r: &i16 = &x; println!("{} {}", r, x.pow(2)); }
// m/p33
fn run_m_p33() { let x; x = 4u8; println!("{}", x.pow(2)); }
// m/p35
fn run_m_p35() { let v: Vec<f64> = vec![1.0]; let m_mp35 = v.iter().fold(0.0, |a, &b| b.max(a)); println!("{}", m_mp35); }
// m/p37
fn run_m_p37() { let mut m_mp37 = 0.0; for &b in &[1.0f64] { m_mp37 = b; } println!("{}", m_mp37.sqrt()); }
// m/p38
fn run_m_p38() { let x = 3; let y: usize = x; println!("{}", x.count_ones() as usize + y); }
// m/p39
fn run_m_p39() { const NMP39: u32 = 3; let x = NMP39; println!("{}", x.pow(2)); }
// m/p40
fn run_m_p40() { let x = i32::MAX; println!("{}", x.wrapping_add(1)); }
fn main() {
    run_a_p14();
    run_a_p16();
    run_a_p18();
    run_b_p08();
    run_b_p09();
    run_b_p10();
    run_b_q2();
    run_b_q3();
    run_n_p03();
    run_n_p07();
    run_n_p08();
    run_n_p09();
    run_n_p10();
    run_n_p12();
    run_n_p13();
    run_n_p16();
    run_n_p18();
    run_n_p21();
    run_n_p27();
    run_m_p01();
    run_m_p02();
    run_m_p03();
    run_m_p04();
    run_m_p05();
    run_m_p06();
    run_m_p07();
    run_m_p08();
    run_m_p10();
    run_m_p11();
    run_m_p13();
    run_m_p14();
    run_m_p20();
    run_m_p21();
    run_m_p22();
    run_m_p23();
    run_m_p26();
    run_m_p27();
    run_m_p29();
    run_m_p30();
    run_m_p31();
    run_m_p32();
    run_m_p33();
    run_m_p35();
    run_m_p37();
    run_m_p38();
    run_m_p39();
    run_m_p40();
}
