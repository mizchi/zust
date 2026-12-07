use std::ptr::NonNull;

struct Value<'a>(&'a u32);

struct Buffer<'a> {
    pointer: NonNull<Value<'a>>,
    count: usize,
}

impl<'a> Buffer<'a> {
    fn parts(&mut self) -> (NonNull<Value<'a>>, &mut usize) {
        (self.pointer, &mut self.count)
    }

    fn replace(&mut self, replacement: NonNull<Value<'a>>) -> NonNull<Value<'a>> {
        let (old, &mut count) = self.parts();
        self.pointer = replacement;
        self.count = count + 1;
        old
    }
}

fn main() {
    let original = Value(&17);
    let replacement = Value(&29);
    let mut buffer = Buffer { pointer: NonNull::from(&original), count: 0 };
    let old = buffer.replace(NonNull::from(&replacement));
    unsafe { println!("{} {} {}", old.as_ref().0, buffer.pointer.as_ref().0, buffer.count); }
}
