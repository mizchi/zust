// An integer literal behind a reference passed as a type parameter bounded by traits of the program's (`load(&n)` with
// `fn load<T: LoadQuery<'a>>` and `impl<'a> LoadQuery<'a> for &'a u8` only): the integer type whose reference
// implements them, as rustc selects `&{integer}: LoadQuery<'a>`, not the i32 default.
trait LoadQuery<'a>: Sized {
    fn get(self) -> u8 {
        1
    }
}
impl<'a> LoadQuery<'a> for &'a u8 {}

trait Wide: Sized {
    fn wide(self) -> u64;
}
impl Wide for &u16 {
    fn wide(self) -> u64 {
        *self as u64 + 1000
    }
}
impl Wide for &mut u32 {
    fn wide(self) -> u64 {
        *self as u64 + 2000
    }
}

fn load<'a, T: LoadQuery<'a>>(this: T) -> u8 {
    this.get()
}
fn widen<T: Wide>(t: T) -> u64 {
    t.wide()
}

fn main() {
    let n = 0;
    let a = load(&n);
    let m = 7;
    let b = widen(&m);
    let mut k = 9;
    let c = widen(&mut k);
    println!("{} {} {} {}", a, b, c, std::mem::size_of_val(&k));
}
