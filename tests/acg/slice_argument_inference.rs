#[repr(transparent)]
struct Sample<T>([T]);

fn sample<T>(v: &Vec<T>) -> &Sample<T> {
    // The source and destination are slice pointers with identical metadata.
    unsafe { std::mem::transmute::<&[_], _>(v) }
}

fn identity<T>(v: T) -> T {
    v
}

fn main() {
    let mut v = vec![3.0, 4.0];
    let s = sample(&v);
    println!("{} {}", s.0.len(), s.0[1]);
    identity::<&mut [_]>(&mut v)[0] = 5.0;
    let array = [8u8, 9, 10];
    println!("{} {}", identity::<&[_]>(&v)[0], identity::<&[_]>(&array).len());
}
