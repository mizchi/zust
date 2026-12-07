use std::mem::ManuallyDrop;
use std::ptr;

struct Guard<T, F> {
    value: ManuallyDrop<T>,
    cleanup: ManuallyDrop<F>,
}

fn extract<T, F>(value: Guard<T, F>) -> T {
    let mut guard = ManuallyDrop::new(value);
    unsafe {
        let value = ptr::read(&*guard.value);
        ManuallyDrop::drop(&mut guard.cleanup);
        value
    }
}

fn extract_raw<T, F>(value: Guard<T, F>) -> T {
    let guard = ManuallyDrop::new(value);
    unsafe {
        let value = ptr::read(&raw const guard.value);
        let cleanup = ptr::read(&raw const guard.cleanup);
        drop(ManuallyDrop::into_inner(cleanup));
        ManuallyDrop::into_inner(value)
    }
}

fn main() {
    let mut buffer = [5u8, 7];
    let value = Guard {
        value: ManuallyDrop::new(&mut buffer[..]),
        cleanup: ManuallyDrop::new(String::from("cleanup")),
    };
    let taken = extract(value);
    taken[1] = 42;
    println!("{:?}", buffer);

    let value = Guard {
        value: ManuallyDrop::new(&mut buffer[..]),
        cleanup: ManuallyDrop::new(String::from("cleanup")),
    };
    let taken = extract_raw(value);
    taken[0] = 29;
    println!("{:?}", buffer);

    let number = 17u8;
    let references = unsafe { ptr::read(&[&number]) };
    println!("{}", references[0]);
}
