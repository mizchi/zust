// std's one-field variants as fn values, `.map(IpAddr::V4)` (ipnet), and `<T as Tr>::m(t)` of a `T: ?Sized + Tr` given a
// `dyn Tr`: the object's method, not a blanket impl's whose bound it does not meet (dyn-clone's `clone_box`)
use std::net::{IpAddr, Ipv4Addr};
use std::ptr;
trait DynClone {
    fn __clone_box(&self) -> *mut ();
}
impl<T: Clone> DynClone for T {
    fn __clone_box(&self) -> *mut () {
        Box::<T>::into_raw(Box::new(self.clone())) as *mut ()
    }
}
fn clone_box<T>(t: &T) -> Box<T>
where
    T: ?Sized + DynClone,
{
    let mut fat_ptr = t as *const T;
    unsafe {
        let data_ptr = ptr::addr_of_mut!(fat_ptr) as *mut *mut ();
        assert_eq!(*data_ptr as *const (), t as *const T as *const ());
        *data_ptr = <T as DynClone>::__clone_box(t);
    }
    unsafe { Box::from_raw(fat_ptr as *mut T) }
}
#[derive(Clone, Debug)]
struct S(u8);
fn main_dyn() {
    let b = clone_box(&S(4));
    let d: Box<dyn DynClone> = Box::new(S(5));
    let e = clone_box(&*d);
    println!("{:?} {}", b, !e.__clone_box().is_null());
}
enum Mine2 {
    A(u8),
}
fn main_ctor() {
    let a = Some(Ipv4Addr::new(10, 0, 0, 1)).map(IpAddr::V4);
    let m = Some(3u8).map(Mine2::A);
    println!("{:?} {}", a, matches!(m, Some(Mine2::A(3))));
}
fn main() {
    main_dyn();
    main_ctor();
}
