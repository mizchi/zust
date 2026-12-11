fn first() -> i32 {
    1
}
fn second() -> i32 {
    2
}

fn job_key(data: *const (), callback: fn() -> i32) -> impl Eq {
    (data, callback)
}

fn main() {
    let data = std::ptr::null();
    assert!(job_key(data, first) == job_key(data, first));
    assert!(job_key(data, first) != job_key(data, second));
}
