// `(n + 1) as _` in a match arm: the type of the pattern's binding, which its use gives.
#[derive(Debug)]
struct Param(usize);

fn number(s: &str) -> Result<(isize, &str), ()> {
    let n = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if n == 0 {
        Err(())
    } else {
        Ok((s[..n].parse().unwrap(), &s[n..]))
    }
}

fn param(input: &str) -> (Param, &str) {
    let (number, input) = match number(input) {
        Ok((number, input)) => ((number + 1) as _, input),
        Err(_) => (0, input),
    };
    (Param(number), input)
}

fn main() {
    println!("{:?} {:?}", param("12_"), param("_"));
}
