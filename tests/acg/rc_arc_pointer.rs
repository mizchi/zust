use std::fmt::Pointer;
use std::rc::Rc;
use std::sync::Arc;

fn same_pointer<T: Pointer, U: ?Sized>(owner: T, pointer: *const U) -> bool {
    format!("{owner:>32p}") == format!("{pointer:>32p}")
}

fn main() {
    let arc = Arc::new(23u16);
    let rc = Rc::new(42u8);
    println!("{}", same_pointer(arc.clone(), Arc::as_ptr(&arc)));
    println!("{}", same_pointer(rc.clone(), Rc::as_ptr(&rc)));

    let wide: Arc<str> = Arc::from("arc");
    let raw = Arc::as_ptr(&wide);
    println!("{}", format!("{wide:p}") == format!("{raw:p}"));
}
