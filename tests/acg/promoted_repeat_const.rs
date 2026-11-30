// A repeat expression of constants (`[Tag(0xFF); 4]`, `[Tag::EMPTY; W]`) borrowed as `&'static`: promoted to static data,
// as rustc does, so the reference outlives the function (hashbrown's `Group::static_empty`, `&ALIGNED_TAGS.tags` of a
// constant `[Tag::EMPTY; Group::WIDTH]`). It was a frame temporary, and the function returned a dangling reference.
#[derive(Copy, Clone)]
pub struct Tag(pub u8);

impl Tag {
    pub const EMPTY: Tag = Tag(0b1111_1111);
}

pub struct Group(u64, u64);

impl Group {
    pub const WIDTH: usize = 16;

    pub const fn static_empty() -> &'static [Tag; Group::WIDTH] {
        #[repr(C)]
        struct AlignedTags {
            _align: [Group; 0],
            tags: [Tag; Group::WIDTH],
        }
        const ALIGNED_TAGS: AlignedTags = AlignedTags { _align: [], tags: [Tag::EMPTY; Group::WIDTH] };
        &ALIGNED_TAGS.tags
    }
}

#[derive(Copy, Clone)]
pub struct N {
    v: u8,
}

const A: [u8; 4] = [9; 4];
const B: [Tag; 4] = [Tag(8); 4];
const C: [N; 3] = [N { v: 7 }; 3];
const W: usize = 3;

fn a() -> &'static [u8; 4] {
    &A
}

fn b() -> &'static [Tag; 4] {
    &B
}

fn c() -> &'static [N; 3] {
    &C
}

fn d() -> &'static [Tag; 2] {
    &[Tag(6); 2]
}

fn e() -> &'static [Tag; 3] {
    &[Tag::EMPTY; W]
}

fn clobber(n: u64) -> u64 {
    let x = [n; 32];
    x.iter().sum()
}

fn main() {
    let empty = Group::static_empty();
    let (a, b, c, d, e) = (a(), b(), c(), d(), e());
    println!("{}", clobber(3));
    println!("{} {} {}", empty.len(), empty[0].0, empty[15].0);
    println!("{:?} {} {} {} {}", a, b[3].0, c[2].v, d[1].0, e[2].0);
}
