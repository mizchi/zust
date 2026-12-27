// `TryFrom::try_from(x)` of an integer without a Self type: the target is what the `let`, the result type or the
// adapter after it says ("`TryFrom::try_from` has no implementation for `u32`" before), also by std's full path and
// beside a program's own impl (plotters' bitmap backends)
use std::num::TryFromIntError;

#[derive(Debug)]
struct Even(u8);

impl TryFrom<u8> for Even {
    type Error = String;
    fn try_from(v: u8) -> Result<Even, String> {
        if v % 2 == 0 {
            Ok(Even(v))
        } else {
            Err(format!("odd {v}"))
        }
    }
}

fn mapped(h: u32) -> Result<u8, String> {
    let height: u8 = std::convert::TryFrom::try_from(h).map_err(|_| "too high".to_string())?;
    Ok(height)
}

fn or(h: u32) -> u8 {
    let x: u8 = TryFrom::try_from(h).unwrap_or(7);
    x
}

fn opt(h: u32) -> Option<u8> {
    TryFrom::try_from(h).ok()
}

fn or_else(h: u32) -> u8 {
    TryFrom::try_from(h).unwrap_or_else(|_| 9)
}

fn whole(x: u32) -> Result<u16, TryFromIntError> {
    std::convert::TryFrom::try_from(x)
}

fn question(x: u32) -> Result<u16, TryFromIntError> {
    let r: u16 = std::convert::TryFrom::try_from(x)?;
    Ok(r)
}

fn even(x: u8) -> Result<Even, String> {
    TryFrom::try_from(x)
}

fn even_question(x: u8) -> Result<Even, String> {
    let e: Even = TryFrom::try_from(x)?;
    Ok(e)
}

fn even_opt(x: u8) -> Option<Even> {
    std::convert::TryFrom::try_from(x).ok()
}

fn main() {
    println!("{:?} {:?} {} {}", mapped(4), mapped(400), or(1), or(300));
    println!("{:?} {:?} {} {}", opt(300), opt(30), or_else(300), or_else(3));
    println!(
        "{:?} {:?} {:?} {:?}",
        whole(70000),
        whole(7),
        question(65535),
        question(65536)
    );
    println!("{:?} {:?} {:?} {:?}", even(1), even(8), even_question(2), even_opt(3));
    let a: Result<u8, _> = TryFrom::try_from(300);
    let b: u16 = TryFrom::try_from(-5i32).unwrap_or(9);
    let c: usize = TryFrom::try_from(7u64).expect("a small one");
    println!("{} {b} {c} {:?}", a.is_err(), Even::try_from(2u8));
    let all = [1u32, 2]
        .iter()
        .map(|&x| TryFrom::try_from(x))
        .collect::<Result<Vec<u8>, TryFromIntError>>();
    println!("{:?}", all);
}
