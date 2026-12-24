#[repr(align(16))]
struct Aligned;

static ITEM: Aligned = Aligned;

fn main() {
    let ptr: *const Aligned = &Aligned;
    assert_eq!(ptr.addr(), 16);
    assert_ne!(ptr, &ITEM as *const Aligned);
    let empty = Box::<[u64]>::default();
    assert_eq!(empty.as_ptr(), (&[]).as_ptr());
    assert_eq!(empty.as_ptr().addr(), 8);
    let mut vec = empty.into_vec();
    vec.push(42);
    println!("{:?}", vec);
    drop(Box::<[Aligned]>::default());
}
