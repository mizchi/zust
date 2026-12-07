fn reject<'a, F, R>(value: &'a mut u8, f: F)
where
    F: FnOnce(&'a mut u8) -> R,
    R: std::fmt::Display,
{
    let held = f(&mut *value);
    *value = 7;
    println!("{held}");
}

fn identity(value: &mut u8) -> &mut u8 {
    value
}

fn main() {
    let mut value = 3;
    reject(&mut value, identity as fn(&mut u8) -> &mut u8);
}
