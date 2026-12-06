use std::mem::ManuallyDrop;
struct Log(u32);
impl Drop for Log {
    fn drop(&mut self) { println!("{}", self.0); }
}

trait Erased {}
impl Erased for Log {}

fn main() {
    let mut text = "still here";
    let ptr: *mut &str = &mut text;
    unsafe { ptr.drop_in_place(); }
    println!("{}", text);

    let mut values = ManuallyDrop::new([Log(7), Log(13)]);
    let ptr: *mut [Log] = &mut *values;
    unsafe { ptr.drop_in_place(); }

    let mut object = ManuallyDrop::new(Log(29));
    let ptr: *mut dyn Erased = &mut *object;
    unsafe { ptr.drop_in_place(); }
}
