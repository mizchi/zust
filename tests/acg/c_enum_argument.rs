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
#[repr(C)]
enum Packet {
    Header(u8, u16, u8),
    End,
}
fn main() {
    assert_eq!(std::mem::size_of::<Packet>(), 12);
    assert_eq!(std::mem::align_of::<Packet>(), std::mem::align_of::<i32>());
    println!("{} {}", std::mem::size_of::<Form>(), unsafe {
        abs(Form::Second)
    });
}
