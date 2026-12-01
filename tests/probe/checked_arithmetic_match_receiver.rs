macro_rules! checked {
    ($left:expr, $method:ident, $right:expr) => {{
        match $left.$method($right) {
            Some(n) => n,
            None => return Err(()),
        }
    }};
}

fn shift(pos: usize, total: usize) -> Result<usize, ()> {
    let n = checked!(checked!(checked!(total, checked_sub, pos), checked_sub, 1), checked_mul, 7);
    Ok(n)
}

fn main() {
    println!("{:?}", shift(1, 3));
    println!("{:?}", shift(3, 1));
}
