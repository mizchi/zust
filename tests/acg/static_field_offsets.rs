#[repr(C)]
struct Four {
    first: u32,
    second: u32,
    third: u32,
    last: u32,
}
static DATA: Four = Four {
    first: 1,
    second: 2,
    third: 3,
    last: 4,
};
static WORDS: isize = unsafe {
    let a = &DATA.first as *const u32;
    let b = &DATA.third as *const u32;
    b.offset_from(a)
};
static BACK: isize = unsafe {
    let end = (&DATA.last as *const u32).offset(1);
    let b = &DATA.second as *const u32;
    b.offset_from(end)
};
static SAME: bool = unsafe {
    let a = &DATA.first as *const u32;
    let b = &DATA.second as *const u32;
    a.offset_from(b) == 0
};
fn main() {
    println!("{} {} {}", WORDS, BACK, SAME);
}
