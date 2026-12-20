#[repr(C)]
#[derive(Copy, Clone)]
enum Form {
    First = 2,
    Second = 4,
    Third = 6,
}
unsafe extern "C" {
    fn abs(value: Form) -> i32;
}
fn main() {
    println!("{} {}", std::mem::size_of::<Form>(), unsafe {
        abs(Form::Second)
    });
}
