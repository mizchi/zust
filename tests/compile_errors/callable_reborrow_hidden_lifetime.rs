type Borrow<'a> = &'a mut u8;

fn identity(value: &mut u8) -> &mut u8 { value }

fn reject<F: FnOnce(&mut u8) -> Borrow>(f: F) {
    let mut value = 3;
    let held = f(&mut value);
    value = 7;
    println!("{held} {value}");
}

fn main() {
    reject(identity);
}
