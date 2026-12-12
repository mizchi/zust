trait Convert<P> {
    fn convert(self) -> P;
}

impl<T> Convert<*mut T> for *mut T {
    fn convert(self) -> *mut T {
        self
    }
}

impl Convert<*mut u16> for *mut u32 {
    fn convert(self) -> *mut u16 {
        self.cast()
    }
}

struct Handle<P>(P);

impl<P> Handle<P> {
    fn new<T: Convert<P>>(ptr: T) -> Result<Self, ()> {
        Ok(Self(ptr.convert()))
    }
}

type TypedHandle<T> = Handle<*mut T>;

fn wrap(ptr: *mut u8) -> Result<TypedHandle<i32>, ()> {
    let result: TypedHandle<i32> = TypedHandle::new(ptr.cast())?;
    Ok(result)
}

fn main() {
    let mut value = 37i32;
    let ptr = (&mut value as *mut i32).cast::<u8>();
    let wrapped = wrap(ptr).unwrap();
    println!("{}", unsafe { *wrapped.0 });
}
