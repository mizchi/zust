#[repr(C)]
struct Return<T> {
    first: T,
    second: (),
    third: (),
}

extern "C" fn wrap(value: u32, _: ()) -> Return<u32> {
    Return { first: value, second: (), third: () }
}

fn main() {
    let f: extern "C" fn(u32, ()) -> Return<u32> = wrap;
    println!("{}", f(41, ()).first);
    println!("{}", wrap(42, ()).first);
}
