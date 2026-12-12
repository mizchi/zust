macro_rules! has_embedded_nul {
    ($text:expr) => {
        ::core::iter::Iterator::any(&mut ::core::primitive::str::bytes($text), |b| b == 0)
    };
}

fn main() {
    let contains_nul = has_embedded_nul!("x\0y");
    let no_nul = has_embedded_nul!("plain");
    let byte_len = std::primitive::str::len("見");
    let plain_len = str::len("abc");
    println!("{contains_nul} {no_nul} {byte_len} {plain_len}");
}
