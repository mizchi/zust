// A method of std's scalars and strs by its name (`as_bytes`, `len`) on a struct of the program that has none of its
// own but derefs to one: the target's, as other methods are found (allocator-api2's `self.as_bytes().into()` in `impl
// Clone for Box<str>`, its own `impl<T: ?Sized> Deref for Box<T>`). The type inference took it for the scalar's on
// the struct itself.
pub struct MyBox<T: ?Sized>(*const T);

impl<T: ?Sized> core::ops::Deref for MyBox<T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.0 }
    }
}

impl<T> From<T> for MyBox<T> {
    fn from(t: T) -> MyBox<T> {
        MyBox(Box::into_raw(Box::new(t)))
    }
}

impl<T: Copy> From<&[T]> for MyBox<[T]> {
    fn from(s: &[T]) -> MyBox<[T]> {
        MyBox(Box::into_raw(s.to_vec().into_boxed_slice()))
    }
}

impl Clone for MyBox<str> {
    fn clone(&self) -> Self {
        let buf: MyBox<[u8]> = self.as_bytes().into();
        MyBox(buf.0 as *const str)
    }
}

fn count(s: &MyBox<str>) -> usize {
    let b: &[u8] = s.as_bytes();
    b.len() + s.len()
}

fn bytes(s: &MyBox<str>) -> Vec<u8> {
    s.as_bytes().into()
}

fn main() {
    let s: MyBox<str> = MyBox(Box::into_raw(String::from("hey").into_boxed_str()));
    let t = s.clone();
    println!("{} {} {:?}", &*t, count(&s), bytes(&t));
    let n: MyBox<u32> = 7u32.into();
    println!("{}", *n);
}
