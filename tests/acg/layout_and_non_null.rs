use std::{alloc::Layout, ptr::NonNull};

#[repr(C)]
struct Footer {
    one: usize,
    two: [u32; 3],
}

struct Embedded {
    layout: Layout,
    data: u8,
}

static SHARED: Layout = Layout::new::<Footer>();
static RECORD: Embedded = Embedded { layout: Layout::new::<Footer>(), data: 17 };

fn main() {
    let expected = Layout::new::<Footer>();
    println!("{} {} {}", SHARED == expected, RECORD.layout == expected, RECORD.data);

    let data = [1u8, 2, 3];
    let thin = NonNull::from(&data[0]);
    let fat = NonNull::from(&data[..]);
    let raw_thin = data.as_ptr();
    let raw_fat = &data[..] as *const [u8];
    println!("{} {} {} {}", format!("{thin:p}") == format!("{raw_thin:p}"),
        format!("{thin:#p}") == format!("{raw_thin:#p}"), format!("{thin:>24p}") == format!("{raw_thin:>24p}"),
        format!("{fat:p}") == format!("{raw_fat:p}"));
}
