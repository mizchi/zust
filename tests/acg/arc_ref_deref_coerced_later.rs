// A local `&Arc<T>` passed first where `&Arc<T>` is taken, then where `&T` is (a deref coercion): it stays a
// `&Arc<T>` (tokio's `CurrentThread::shutdown`: `let handle = handle.as_current_thread(); self.take_core(handle)` then
// `shutdown2(core, handle)`, #743). The type inference linked the two references, and the local took the type of the
// last call's parameter
use std::rc::Rc;
use std::sync::Arc;

struct Handle {
    n: u32,
}

fn take(h: &Arc<Handle>) -> u32 {
    h.n
}

fn use_h(handle: &Handle) -> u32 {
    handle.n * 10
}

fn take_rc(h: &Rc<Handle>) -> u32 {
    h.n + 1
}

fn as_arc(a: &Arc<Handle>) -> &Arc<Handle> {
    a
}

fn main() {
    let a = Arc::new(Handle { n: 7 });
    let handle = &a;
    let x = take(handle);
    println!("{}", x + use_h(handle));

    let handle = as_arc(&a);
    let x = take(handle);
    let f = || use_h(handle);
    println!("{} {}", x, f());

    let r = Rc::new(Handle { n: 2 });
    let rh = &r;
    let y = take_rc(rh);
    println!("{} {}", y, use_h(rh));
}
