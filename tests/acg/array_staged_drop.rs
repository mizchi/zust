use std::panic::catch_unwind;

struct Value(u8);
impl Drop for Value {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn build(mode: u8) {
    let values = [
        Value(1),
        Value(2),
        match mode {
            0 => return,
            1 => panic!("stop"),
            _ => Value(3),
        },
        Value(4),
    ];
    println!("filled {} {}", values[0].0, values[3].0);
}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    build(0);
    println!("returned");
    assert!(catch_unwind(|| build(1)).is_err());
    println!("caught");
    build(2);
}
