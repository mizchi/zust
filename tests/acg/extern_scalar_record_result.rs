// A vtable points to a function returning a single-field status code.
#[repr(transparent)]
struct Status(i32);

type Callback = unsafe extern "system" fn(i32) -> Status;

unsafe extern "system" fn increment(n: i32) -> Status {
    Status(n + 1)
}

struct Table {
    callback: Callback,
}
const TABLE: Table = Table { callback: increment };

fn main() {
    println!("{}", unsafe { (TABLE.callback)(-42).0 });
}
