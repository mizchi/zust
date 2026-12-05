// A deref coercion to a parameter whose type parameters the call decides: `&Box<Vec<u8>>`, `&Rc<Vec<u8>>` and a
// user's `&W<Vec<u8>>` for `&Vec<T>`, and tokio's `Wake::wake_by_ref(&arc)` of a `ManuallyDrop<Arc<T>>` for
// `&Arc<Self>`
use std::mem::ManuallyDrop;
use std::ops::Deref;
use std::sync::Arc;

struct W<T>(T);
impl<T> Deref for W<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

fn first<T: Copy>(v: &Vec<T>) -> T {
    v[0]
}

trait Wake: Send + Sync + Sized + 'static {
    fn wake(arc_self: Arc<Self>) {
        Self::wake_by_ref(&arc_self)
    }
    fn wake_by_ref(arc_self: &Arc<Self>);
}

struct H(u8);
impl Wake for H {
    fn wake_by_ref(arc_self: &Arc<Self>) {
        println!("wake {}", arc_self.0);
    }
}

unsafe fn wake_by_ref_arc_raw<T: Wake>(data: *const ()) {
    let arc = ManuallyDrop::new(unsafe { Arc::<T>::from_raw(data.cast()) });
    Wake::wake_by_ref(&arc);
}

fn main() {
    let b = Box::new(vec![5u8, 6]);
    let r = std::rc::Rc::new(vec![7u16]);
    let w = W(vec!['x', 'y']);
    println!("{} {} {}", first(&b), first(&r), first(&w));
    let a = Arc::new(H(9));
    let p = Arc::as_ptr(&a) as *const ();
    unsafe { wake_by_ref_arc_raw::<H>(p) };
    Wake::wake(a);
}
