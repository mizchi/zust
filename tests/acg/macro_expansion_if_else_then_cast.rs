// A macro's expansion that a block-like expression only begins, `if .. { .. } else { .. } as i32` (unsafe-libyaml
// 0.2's AS_HEX_AT!): rustc reads it as one expression, the cast of the `if`, also as an operand of another one.
macro_rules! as_hex {
    ($b:expr) => {
        if $b >= b'A' && $b <= b'F' {
            $b - b'A' + 10
        } else if $b >= b'a' && $b <= b'f' {
            $b - b'a' + 10
        } else {
            $b - b'0'
        } as i32
    };
}

macro_rules! pick {
    ($c:expr, $x:expr) => {
        match $c {
            true => $x,
            false => 0,
        } + 1
    };
}

fn main() {
    let s = b"7f";
    let octet: u8 = ((as_hex!(s[0]) << 4) + as_hex!(s[1])) as u8;
    let x = as_hex!(b'C');
    println!("{} {} {}", octet, x, pick!(octet > 100, 40) * 2);
}
