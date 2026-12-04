use std::ptr::NonNull;
use std::collections::HashSet;
struct Header {
    v: Vec<u8>,
}
#[derive(Clone)]
struct RawTask {
    ptr: NonNull<Header>,
}
impl Copy for RawTask {}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
struct Id(NonNull<Header>);
fn is_copy<T: Copy>(_: T) {}
fn main() {
    let mut h = Header { v: vec![1] };
    let r = RawTask { ptr: NonNull::from(&mut h) };
    let q = r;
    println!("{}", unsafe { r.ptr.as_ref().v.len() + q.ptr.as_ref().v.len() });
    is_copy(r.ptr);
    is_copy(r);
    let a = Id(r.ptr);
    let b = a;
    println!("{} {}", a == b, a.0 == q.ptr);
    let s = format!("{:?}", r.ptr);
    println!("{}", s.starts_with("0x"));
    println!("{}", format!("{:?}", a).starts_with("Id(0x"));
    let mut set = HashSet::new();
    set.insert(r.ptr);
    set.insert(q.ptr);
    println!("{}", set.len());
    println!("{:?}", r.ptr.cmp(&q.ptr));
    let d: NonNull<u8> = NonNull::dangling();
    let o: Option<NonNull<u8>> = Some(d);
    let o2 = o;
    println!("{}", o == o2);
    let mut x = 5u32;
    let nx = NonNull::new(&mut x as *mut u32).unwrap();
    let ny = nx.clone();
    unsafe { *ny.as_ptr() += 1 };
    println!("{}", unsafe { *nx.as_ref() });
    let sl: NonNull<[u8]> = NonNull::from(&mut [1u8, 2, 3][..]);
    let sl2 = sl;
    println!("{} {}", sl.len(), sl == sl2);
}
