// `u32::try_into(x)` and `TryInto::try_into(x)` of an integer, with no target written:
// the target comes from the call's use, as for `x.try_into()`
use std::convert::TryInto;

// (a program's own impl of TryInto for an integer type is called as written)
struct W(u8);
impl TryInto<W> for u16 {
    type Error = ();
    fn try_into(self) -> Result<W, ()> {
        if self < 256 { Ok(W(self as u8)) } else { Err(()) }
    }
}

fn narrow(x: u64) -> Option<i8> {
    TryInto::try_into(x).ok()
}

fn main() {
    let a: i32 = u32::try_into(5u32).unwrap();
    let b: u8 = TryInto::try_into(300u32).unwrap_or(7);
    let c: i16 = i32::try_into(-3i32).unwrap();
    let d: Result<u8, _> = u32::try_into(200u32);
    let e: i32 = u32::try_into(5u32).expect("fits");
    let f: usize = u64::try_into(10u64).unwrap_or_default();
    let g: u8 = std::convert::TryInto::try_into(200u32).unwrap_or(1);
    let h: u8 = u32::try_into(300).unwrap_or(9);
    let i: i64 = u8::try_into(200).unwrap();
    let j: u8 = i32::try_into(-3).unwrap_or(4);
    println!("{a} {b} {c} {d:?} {e} {f} {g} {h} {i} {j}");
    println!("{:?} {:?}", narrow(5), narrow(500));
    let w: W = TryInto::try_into(7u16).unwrap();
    let k: Result<W, ()> = TryInto::try_into(300u16);
    println!("{} {}", w.0, k.is_err());
}
