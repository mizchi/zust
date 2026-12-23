#![allow(unused_variables)]
struct Trace(usize);
impl Drop for Trace {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn unpack([first, ref mut second, ref middle @ .., last]: [Trace; 5]) {
    println!("{} {} {} {}", first.0, second.0, middle.len(), last.0);
    second.0 += 10;
}

fn main() {
    unpack([Trace(1), Trace(2), Trace(3), Trace(4), Trace(5)]);
    let items = [Trace(6), Trace(7), Trace(8)];
    let [_, item, _] = items;
    println!("{}", item.0);
    let data = vec![1usize, 2];
    let expected = [1, 2];
    assert_eq!(&data, &expected);
    if let None::<u8> = Some(2) { panic!(); }
}
