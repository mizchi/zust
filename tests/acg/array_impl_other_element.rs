// An impl for one element type of arrays (or slices) is not the method of
// another element type's: those calls reach the slice's inherent method.
pub unsafe trait WriteBuf {
    fn as_mut_ptr(&mut self) -> *mut u8;
    fn capacity(&self) -> usize;
}

unsafe impl<const N: usize> WriteBuf for [u8; N] {
    fn as_mut_ptr(&mut self) -> *mut u8 {
        self.as_mut_slice().as_mut_ptr()
    }
    fn capacity(&self) -> usize {
        N * 100
    }
}

trait Total {
    fn len(&self) -> usize;
}

impl Total for [u16] {
    fn len(&self) -> usize {
        self.iter().map(|&x| x as usize).sum()
    }
}

fn main() {
    let mut bytes = [7u8; 4];
    let p = WriteBuf::as_mut_ptr(&mut bytes);
    println!("{} {}", unsafe { *p }, bytes.capacity());

    let mut words = [5u64; 32];
    let q: *mut u64 = words.as_mut_ptr();
    unsafe { *q.add(1) = 9 };
    println!("{} {}", words[0], words[1]);

    let mut small = [3i16, 4];
    let r = small.as_mut_ptr();
    let mut fds = [0i32; 2];
    let f: *mut i32 = fds.as_mut_ptr();
    unsafe { *f.add(1) = 6 };
    println!("{} {:?}", unsafe { *r.add(1) }, fds);

    // (an array of literals is the impl's `[u8; N]`, as rustc's probe takes it)
    let mut zeros = [0; 4];
    let z = zeros.as_mut_ptr();
    unsafe { *z = 255 };
    println!("{} {}", zeros[0], zeros.capacity());

    let halves: &[u16] = &[1, 2, 3];
    let ints: &[u32] = &[1, 2, 3];
    println!("{} {}", Total::len(halves), ints.len());
}
