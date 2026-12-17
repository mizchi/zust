// Raw pointer and NonZero APIs hashbrown 0.17 uses: `p.cast()` without a turbofish into `slice::from_raw_parts_mut`
// (its pointee from the slice the use wants), `copy_to` / `copy_from` / `_nonoverlapping`, `addr`, `is_aligned`,
// `ptr::without_provenance` / `_mut`, and `NonZeroU16::leading_zeros` / `trailing_zeros` (its bitmask)
use std::mem::MaybeUninit;
use std::num::NonZeroU16;
use std::ptr;
use std::slice;

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(transparent)]
struct Tag(u8);

struct Table {
    ctrl: ptr::NonNull<u8>,
    n: usize,
}

impl Table {
    fn ctrl_slice(&mut self) -> &mut [MaybeUninit<Tag>] {
        unsafe { slice::from_raw_parts_mut(self.ctrl.as_ptr().cast(), self.n) }
    }
}

#[repr(align(16))]
struct Group([u8; 16]);

fn main() {
    let z = NonZeroU16::new(0b0000_0100_0000_0000).unwrap();
    println!("{} {}", z.leading_zeros(), z.trailing_zeros());
    let mut buf = [1u8, 2, 3, 4, 0, 0, 0, 0];
    let p = buf.as_mut_ptr();
    unsafe {
        p.copy_to(p.add(4), 4);
        p.add(4).copy_from(p, 2);
        p.copy_to_nonoverlapping(p.add(6), 1);
    }
    println!("{:?}", buf);
    let mut value = 19u8;
    let address = (&raw mut value) as usize;
    let writable: *mut u8 = core::ptr::with_exposed_provenance_mut(address);
    unsafe { *writable = 23; }
    let readable = ptr::with_exposed_provenance::<u8>(address);
    assert_eq!(unsafe { *readable }, 23);
    let q: *mut u64 = ptr::without_provenance_mut(8);
    let r: *const u8 = ptr::without_provenance(3);
    println!("{} {} {}", q.addr(), r.addr(), (q as *const u64).is_aligned());
    let g = Group([0; 16]);
    let gp: *const u8 = &g as *const Group as *const u8;
    println!("{} {}", gp.cast::<Group>().is_aligned(), unsafe { gp.add(1) }.is_aligned());
    let mut bytes = vec![7u8, 8, 9];
    let mut t = Table { ctrl: ptr::NonNull::new(bytes.as_mut_ptr()).unwrap(), n: 3 };
    let s = t.ctrl_slice();
    println!("{} {:?}", s.len(), unsafe { s[1].assume_init() });
}
