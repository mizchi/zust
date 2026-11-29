// `size_of::<Self>()` in associated constants: hashbrown's `impl Group { const WIDTH: usize = size_of::<Self>(); }`
// read by an array length, its trait default `const IS_ZERO_SIZED: bool = size_of::<Self>() == 0;` of a blanket impl
// read as `T::IS_ZERO_SIZED`, regex-automata's `const SIZE: usize = size_of::<SmallIndex>();` read by a local's
// array type, and a generic impl's constant, one value per instance
use core::mem::{align_of, size_of};

#[derive(Clone, Copy)]
#[repr(transparent)]
struct Group(u64);

#[derive(Clone, Copy)]
#[repr(transparent)]
struct Tag(u8);

impl Group {
    const WIDTH: usize = size_of::<Self>();
    const ALIGN: usize = align_of::<Self>();

    // (hashbrown's `static_empty` returns `&ALIGNED_TAGS.tags`; by value here: zustc does not promote a reference to
    // a constant to static memory yet)
    const fn empty_tags() -> [Tag; Group::WIDTH] {
        #[repr(C)]
        struct AlignedTags {
            _align: [Group; 0],
            tags: [Tag; Group::WIDTH],
        }
        const ALIGNED_TAGS: AlignedTags = AlignedTags { _align: [], tags: [Tag(0xff); Group::WIDTH] };
        ALIGNED_TAGS.tags
    }
}

#[repr(transparent)]
struct SmallIndex(u32);

impl SmallIndex {
    const SIZE: usize = core::mem::size_of::<SmallIndex>();
}

struct PatternID(SmallIndex);

impl PatternID {
    const SIZE: usize = SmallIndex::SIZE;
}

trait SizedTypeProperties: Sized {
    const IS_ZERO_SIZED: bool = size_of::<Self>() == 0;
}

impl<T> SizedTypeProperties for T {}

trait Width: Sized {
    const BYTES: usize = size_of::<Self>();
}

impl Width for u16 {}
impl Width for [u8; 5] {}
impl Width for Group {
    const BYTES: usize = 2 * size_of::<Self>();
}

struct Holder<T>(T);

impl<T> Holder<T> {
    const SZ: usize = size_of::<T>();
    const SELF_SZ: usize = size_of::<Self>();
}

fn is_zst<T>() -> bool {
    T::IS_ZERO_SIZED
}

fn read(slice: &[u8]) -> u32 {
    let bytes: [u8; PatternID::SIZE] = slice[..PatternID::SIZE].try_into().unwrap();
    u32::from_ne_bytes(bytes)
}

fn main() {
    let tags = Group::empty_tags();
    println!("{} {} {}", Group::WIDTH, Group::ALIGN, tags.len());
    println!("{}", tags.iter().all(|t| t.0 == 0xff));
    println!("{} {}", SmallIndex::SIZE, PatternID::SIZE);
    println!("{} {} {}", is_zst::<()>(), is_zst::<u8>(), is_zst::<Group>());
    println!("{} {} {}", <u16 as Width>::BYTES, <[u8; 5] as Width>::BYTES, <Group as Width>::BYTES);
    println!("{} {} {}", Holder::<u8>::SZ, Holder::<u64>::SZ, Holder::<(u8, u32)>::SELF_SZ);
    println!("{}", read(&[1, 0, 0, 0, 9]));
    let (g, s, p, h) = (Group(3), SmallIndex(1), PatternID(SmallIndex(2)), Holder(1u8));
    println!("{} {} {} {}", g.0, s.0, (p.0).0, h.0);
}
