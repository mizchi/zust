use std::mem::{align_of, align_of_val, size_of, size_of_val};

fn main() {
    let (size, align) = (size_of::<u32>, align_of::<u16>);
    let pointer: fn() -> usize = size;
    println!("{} {} {} {} {}", size_of_val(&size), align_of_val(&align), size(), align(), size_of_val(&pointer));
    let text = String::from("owned");
    let v = vec![1, 2, 3];
    let a = [4, 5];
    for b in [true, false] {
        let s = if b { &text } else if b { &text } else { "borrowed" };
        let slices = [&v, &a[..]];
        println!("{} {} {}", s, slices[0][1], slices[1][0]);
    }
}
