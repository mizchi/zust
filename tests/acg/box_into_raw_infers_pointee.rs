struct Track<T>(T);
impl<T> Track<T> { fn new(value: T) -> Track<T> { Track(value) } }
struct Slot<T>(*const T);
impl<T> Slot<T> { fn new() -> Self { Slot(std::ptr::null()) } }
struct Table<T> { value: std::cell::Cell<*mut Track<Slot<T>>> }
impl<T> Table<T> {
    fn fill(&self) {
        let ptr = Box::into_raw(Box::new(Track::new(Slot::new())));
        self.value.set(ptr);
    }
}
fn main() {
    let table = Table::<u32> { value: std::cell::Cell::new(std::ptr::null_mut()) };
    table.fill();
    let value = unsafe { Box::from_raw(table.value.get()) };
    println!("{}", (value.0).0 == std::ptr::null());
}
