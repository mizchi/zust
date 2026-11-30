// Shapes of allocator-api2's Vec / Box / Unique that zustc took apart: an `if` whose arms are `*mut T` and `*const T`
// (both `*const T`), a `*mut T` local stored in a `*const T` field and then passed for a `*mut T`, `&ManuallyDrop<A>`
// returned as `&A`, a `Copy` impl written with `T: ?Sized` for an instance at `str`, `From::from(x)` of the type
// expected, and `from`s of a generic impl beside one for an instance, told apart by the argument (a literal by its own
// type) and by the result wanted.
use core::marker::PhantomData;
use core::mem::ManuallyDrop;
use core::ptr::NonNull;

fn end_of<T>(begin: *mut T, n: usize) -> *const T {
    let end = if core::mem::size_of::<T>() == 0 {
        begin.cast::<u8>().wrapping_add(n).cast()
    } else {
        unsafe { begin.add(n) as *const T }
    };
    end
}

pub struct It<T, A> {
    buf: NonNull<T>,
    alloc: ManuallyDrop<A>,
    ptr: *const T,
    end: *const T,
}

impl<T, A> It<T, A> {
    pub fn allocator(&self) -> &A {
        &self.alloc
    }
}

fn it_of<T>(v: &mut Vec<T>) -> It<T, u8> {
    unsafe {
        let begin = v.as_mut_ptr();
        let end = end_of(begin, v.len());
        It { buf: NonNull::new_unchecked(begin), alloc: ManuallyDrop::new(7), ptr: begin, end }
    }
}

pub struct Unique<T: ?Sized> {
    pointer: *const T,
    _marker: PhantomData<T>,
}

impl<T: ?Sized> Clone for Unique<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: ?Sized> Copy for Unique<T> {}

impl<T: ?Sized> Unique<T> {
    pub const fn as_ptr(self) -> *mut T {
        self.pointer as *mut T
    }
    pub unsafe fn as_ref(&self) -> &T {
        unsafe { &*(self.as_ptr() as *const T) }
    }
}

pub struct MyVec<T> {
    v: Vec<T>,
}

impl<T: Clone> From<&[T]> for MyVec<T> {
    fn from(s: &[T]) -> MyVec<T> {
        MyVec { v: s.to_vec() }
    }
}

impl From<&str> for MyVec<u8> {
    fn from(s: &str) -> MyVec<u8> {
        From::from(s.as_bytes())
    }
}

pub struct MyBox<T: ?Sized> {
    len: usize,
    _m: PhantomData<*const T>,
}

impl<T> From<T> for MyBox<T> {
    fn from(_: T) -> MyBox<T> {
        MyBox { len: 1, _m: PhantomData }
    }
}

impl<T: Copy> From<&[T]> for MyBox<[T]> {
    fn from(s: &[T]) -> MyBox<[T]> {
        MyBox { len: s.len(), _m: PhantomData }
    }
}

fn main() {
    let mut v = vec![1u32, 2, 3];
    let i = it_of(&mut v);
    println!("{} {}", unsafe { i.end.offset_from(i.ptr) }, i.allocator());
    let _ = i.buf;
    let s: &str = "hey";
    let u = Unique { pointer: s as *const str, _marker: PhantomData };
    let w = u;
    println!("{} {}", unsafe { u.as_ref() }, unsafe { w.as_ref() }.len());
    let a: MyVec<u8> = "hi".into();
    let b: MyVec<u8> = MyVec::from("yo");
    let c = MyVec::from(&[5u8, 6][..]);
    println!("{:?} {:?} {:?}", a.v, b.v, c.v);
    let bytes: MyBox<[u8]> = s.as_bytes().into();
    let one: MyBox<u32> = 7u32.into();
    println!("{} {}", bytes.len, one.len);
}
