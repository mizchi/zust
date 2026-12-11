use std::ptr::NonNull;

fn main() {
    let mut words = [3u16, 5, 8];
    let base = NonNull::new(words.as_mut_ptr()).unwrap();
    let last = unsafe { base.add(2) };
    assert_eq!(unsafe { *last.as_ptr() }, 8);
    assert_eq!(unsafe { base.add(0).as_ptr() }, base.as_ptr());
}
