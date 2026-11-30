// hashbrown's `Group::static_empty` (#433): a `#[repr(C)]` const with a zero-length array for the alignment, local to
// the fn, whose tags (an associated const repeated) are returned as `&'static`. Every empty HashMap reads them
#[derive(Clone, Copy)]
#[repr(transparent)]
struct Tag(u8);
impl Tag {
    const EMPTY: Tag = Tag(0b1111_1111);
}
#[derive(Clone, Copy)]
#[repr(C, align(16))]
struct Group([u8; 16]);
impl Group {
    const WIDTH: usize = 16;
    fn static_empty() -> &'static [Tag; Group::WIDTH] {
        #[repr(C)]
        struct AlignedTags {
            _align: [Group; 0],
            tags: [Tag; Group::WIDTH],
        }
        const ALIGNED_TAGS: AlignedTags = AlignedTags { _align: [], tags: [Tag::EMPTY; Group::WIDTH] };
        &ALIGNED_TAGS.tags
    }
}
static TAGS: [Tag; 2] = [Tag::EMPTY; 2];

fn bytes() -> &'static [u8; 16] {
    #[repr(C)]
    struct Al {
        _a: [u64; 0],
        t: [u8; 16],
    }
    const A: Al = Al { _a: [], t: [0x80; 16] };
    &A.t
}
fn clobber(n: u64) -> u64 {
    let x = [n; 32];
    x.iter().sum()
}

fn main() {
    let e = Group::static_empty();
    let b = bytes();
    println!("{}", clobber(1));
    let s: u32 = e.iter().map(|t| t.0 as u32).sum();
    println!("{} {} {}", s, e[0].0, e[15].0);
    println!("{:?}", b);
    println!("{}", e.as_ptr() as usize % 16);
    println!("{} {}", TAGS[0].0, TAGS[1].0);
}
