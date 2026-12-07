use std::ptr::NonNull;

struct Buffer<'data> {
    value: &'data u32,
    count: usize,
}

impl<'data> Buffer<'data> {
    fn parts<'borrow>(&'borrow mut self) -> (NonNull<&'borrow u32>, &'borrow mut usize) {
        (NonNull::from(&self.value), &mut self.count)
    }
}

fn main() {
    let first = 17;
    let second = 29;
    let mut buffer = Buffer { value: &first, count: 2 };
    let (pointer, &mut count) = buffer.parts();
    buffer.value = &second;
    println!("{} {count}", unsafe { **pointer.as_ref() });
}
