trait Pointer {
    type Target;
    fn as_mut_ptr(&mut self) -> *mut Self::Target;
    fn redirect(&mut self, next: *mut Self::Target);
}

impl Pointer for *mut u8 {
    type Target = u8;

    fn as_mut_ptr(&mut self) -> *mut u8 {
        *self
    }

    fn redirect(&mut self, next: *mut u8) {
        *self = next;
    }
}

struct Managed<P: Pointer> {
    pointer: Option<P>,
}

impl<P: Pointer> Managed<P> {
    fn as_mut_ptr(&mut self) -> *mut P::Target {
        self.pointer.as_mut().unwrap().as_mut_ptr()
    }

    fn redirect(&mut self, next: *mut P::Target) {
        self.pointer.as_mut().unwrap().redirect(next);
    }
}

fn main() {
    let mut first = 37u8;
    let mut next = 42u8;
    let mut managed = Managed { pointer: Some(&mut first as *mut u8) };
    let before = unsafe { *managed.as_mut_ptr() };
    managed.redirect(&mut next);
    println!("{} {}", before, unsafe { *managed.as_mut_ptr() });
}
