static DOUBLE: &(dyn Fn(i32) -> i32 + Sync) =
    (&|x: i32| x * 2) as &(dyn Fn(i32) -> i32 + Sync);

struct Table {
    value: fn() -> u8,
}

trait Entry {
    const TABLE: Table = Table { value: Self::value };
    fn value() -> u8;
}

impl Entry for () {
    fn value() -> u8 { 9 }
}

struct Export;
impl Export {
    #[unsafe(no_mangle)]
    fn exported_method() -> u8 { 17 }
}

fn main() {
    unsafe extern "Rust" { fn exported_method() -> u8; }
    let table = <()>::TABLE;
    println!("{} {} {}", DOUBLE(6), (table.value)(), unsafe { exported_method() });
}
