// A macro wraps each const constructor in a tail-expression block. The
// table must stay alive after its associated constant is read by table().
struct Entry<T> {
    name: &'static str,
    value: T,
}

impl<T> Entry<T> {
    const fn new(name: &'static str, value: T) -> Self {
        Self { name, value }
    }
}

macro_rules! item {
    ($name:expr, $value:expr) => {{ Entry::new($name, $value) }};
}

struct Mode(u32);

impl Mode {
    const READ: Self = Self(1);
    const WRITE: Self = Self(2);
    const LIST: &'static [Entry<Mode>] = &[
        item!("read", Self::READ),
        item!("write", Self::WRITE),
    ];
}

fn table() -> &'static [Entry<Mode>] {
    Mode::LIST
}

fn use_stack() -> u64 {
    let array = std::hint::black_box([0u64; 256]);
    array[180]
}

fn main() {
    let t = table();
    assert_eq!(use_stack(), 0);
    println!("{} {} {} {}", t[0].name, t[0].value.0, t[1].name, t[1].value.0);
}
