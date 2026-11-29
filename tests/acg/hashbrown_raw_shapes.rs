// Shapes of hashbrown 0.17's raw table:
// - a trait's default method through an impl for a slice type (`impl TagSliceExt for [MaybeUninit<Tag>]`, whose
//   `fill_empty` calls `fill_tag`)
// - a call of a `&dyn Fn(&mut Self, usize) -> u64` parameter (`Self` in the Fn bound is the impl's type)
// - a parameter named `size_of` beside `mem::size_of`
// - a generic method whose parameter only its result names, in a method chain the annotation types
//   (`let base: *mut u8 = self.data_end().as_ptr();` with `fn data_end<T>(&self) -> NonNull<T>`)
// - `ptr::swap_nonoverlapping`
use std::mem::{self, MaybeUninit};
use std::ptr::{self, NonNull};

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(transparent)]
struct Tag(u8);

impl Tag {
    const EMPTY: Tag = Tag(0xff);
}

trait TagSliceExt {
    fn fill_tag(&mut self, tag: Tag);
    fn fill_empty(&mut self) {
        self.fill_tag(Tag::EMPTY);
    }
}

impl TagSliceExt for [MaybeUninit<Tag>] {
    fn fill_tag(&mut self, tag: Tag) {
        unsafe { self.as_mut_ptr().write_bytes(tag.0, self.len()) }
    }
}

fn ctrl(t: &mut [MaybeUninit<Tag>; 4]) -> &mut [MaybeUninit<Tag>] {
    &mut t[..]
}

struct Inner {
    ctrl: NonNull<u8>,
    n: usize,
}

impl Inner {
    fn data_end<T>(&self) -> NonNull<T> {
        self.ctrl.cast()
    }

    unsafe fn bucket_ptr(&self, index: usize, size_of: usize) -> *mut u8 {
        unsafe {
            let base: *mut u8 = self.data_end().as_ptr();
            base.sub((index + 1) * size_of)
        }
    }

    fn rehash(&mut self, hasher: &dyn Fn(&mut Self, usize) -> u64, size_of: usize) -> u64 {
        let mut s = 0;
        for i in 0..self.n {
            let p = unsafe { self.bucket_ptr(i, size_of) };
            s += hasher(self, i) + unsafe { *p } as u64;
        }
        s
    }
}

fn main() {
    let mut tags = [MaybeUninit::new(Tag(1)); 4];
    ctrl(&mut tags).fill_empty();
    let s: &mut [MaybeUninit<Tag>] = &mut tags[1..];
    s.fill_tag(Tag(3));
    println!("{:?} {:?}", unsafe { tags[0].assume_init() }, unsafe { tags[2].assume_init() });

    let mut v: Vec<u8> = (0..16).collect();
    let mut inner = Inner { ctrl: unsafe { NonNull::new_unchecked(v.as_mut_ptr().add(16)) }, n: 3 };
    let h = |me: &mut Inner, i: usize| (me.n * 100 + i) as u64;
    println!("{} {}", inner.rehash(&h, 2), mem::size_of::<u32>());
    let (a, b) = unsafe { (inner.bucket_ptr(0, 4), inner.bucket_ptr(1, 4)) };
    unsafe { ptr::swap_nonoverlapping(a, b, 4) };
    let mut x = [1u32, 2, 3];
    let mut y = [7u32, 8, 9];
    unsafe { ptr::swap_nonoverlapping(x.as_mut_ptr(), y.as_mut_ptr().add(1), 2) };
    println!("{:?} {:?} {:?}", v, x, y);
}
