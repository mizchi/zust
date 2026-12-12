struct Handle(u32);

unsafe fn read(handle: &Handle) -> *const u32 {
    &handle.0
}

impl Handle {
    fn project<T>(&self, callback: unsafe fn(&Self) -> *const T) -> *const T {
        unsafe { callback(self) }
    }
}

fn apply<T, R>(value: T, callback: fn(T) -> R) -> R {
    callback(value)
}

fn main() {
    let handle = Handle(31);
    let pointer = handle.project(unsafe { |handle| read(handle) });
    let doubled = apply(6, {
        let _ = ();
        |value: i64| value * 2
    });
    println!("{} {}", unsafe { *pointer }, doubled);
}
