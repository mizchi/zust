// A program's own `iter` whose result borrows nothing of its receiver (hashbrown's `fn iter(&self) -> RawIter<T>`,
// of raw pointers): the loan ends with the call, so `for item in self.table.iter() { self.table.erase(item) }` is fine
use std::marker::PhantomData;
use std::ptr::NonNull;

struct Bucket<T> {
    ptr: NonNull<T>,
}

struct RawIter<T> {
    cur: *mut T,
    end: *mut T,
    _m: PhantomData<T>,
}

impl<T> Iterator for RawIter<T> {
    type Item = Bucket<T>;
    fn next(&mut self) -> Option<Bucket<T>> {
        if self.cur == self.end {
            return None;
        }
        let b = Bucket { ptr: unsafe { NonNull::new_unchecked(self.cur) } };
        self.cur = unsafe { self.cur.add(1) };
        Some(b)
    }
}

struct RawTable<T> {
    data: Vec<T>,
    erased: usize,
}

impl<T> RawTable<T> {
    fn iter(&self) -> RawIter<T> {
        let p = self.data.as_ptr() as *mut T;
        RawIter { cur: p, end: unsafe { p.add(self.data.len()) }, _m: PhantomData }
    }
    unsafe fn erase(&mut self, _item: Bucket<T>) {
        self.erased += 1;
    }
}

struct Map {
    table: RawTable<(u32, u32)>,
}

impl Map {
    fn retain<F: FnMut(&u32, &mut u32) -> bool>(&mut self, mut f: F) {
        unsafe {
            for item in self.table.iter() {
                let &mut (ref key, ref mut value) = &mut *item.ptr.as_ptr();
                if !f(key, value) {
                    self.table.erase(item);
                }
            }
        }
    }
}

fn main() {
    let mut m = Map { table: RawTable { data: vec![(1, 10), (2, 20), (3, 30)], erased: 0 } };
    m.retain(|k, v| {
        *v += 1;
        k % 2 == 1
    });
    println!("{} {:?}", m.table.erased, m.table.data);
}
