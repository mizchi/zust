trait FloatTraits { const EXP_MASK: u64; }
impl FloatTraits for f64 { const EXP_MASK: u64 = 0x7ff; }
struct E {
    data: [u8; if Self::ENABLE { f64::EXP_MASK as usize + 1 } else { 0 }],
}
impl E {
    const ENABLE: bool = cfg!(not(opt_level = "s"));
}
struct F { data: [u8; if Self::ON { 3 } else { 0 }] }
impl F { const ON: bool = cfg!(not(opt_level = "s")); }
fn main() {
    let f = F { data: [1; 3] };
    println!("{}", f.data.len());
    let e = E { data: [1; 2048] };
    println!("{}", e.data.len());
}
