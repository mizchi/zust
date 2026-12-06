trait Erased {
    type Output;
}

struct Concrete;

impl Erased for Concrete {
    type Output = u32;
}

type Callback<T> = unsafe fn(*mut dyn Erased<Output = T>) -> usize;

unsafe fn select<T>(_: *mut dyn Erased<Output = T>) -> usize {
    31
}

fn keep<T>(f: Callback<T>) -> Callback<T> {
    f
}

fn callback<T>() -> Callback<T> {
    keep(select)
}

fn main() {
    let mut data = Concrete;
    let receiver: *mut dyn Erased<Output = u32> = &mut data;
    println!("{}", unsafe { callback::<u32>()(receiver) });
}
