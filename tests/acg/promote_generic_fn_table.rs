// A borrowed constant that names generic fns by a turbofish is promoted to static data, as rustc does: the
// instances are those of the fn it is in (anyhow's `let vtable = &ErrorVTable { object_drop: object_drop::<E>, .. }`)
struct VT { name: fn() -> &'static str, size: fn() -> usize }
fn name_of<T>() -> &'static str { std::any::type_name::<T>() }
fn size_of<T>() -> usize { std::mem::size_of::<T>() }
fn plain() -> usize { 1 }
fn table<T>() -> &'static VT {
    let vt = &VT { name: name_of::<T>, size: size_of::<T> };
    vt
}
fn table_mixed() -> &'static VT {
    let vt = &VT { name: name_of::<u8>, size: plain };
    vt
}
fn main() {
    let a = table::<u32>();
    let b = table::<(u8, u64)>();
    let c = table_mixed();
    println!("{} {}", (a.name)(), (a.size)());
    println!("{} {}", (b.name)(), (b.size)());
    println!("{} {}", (c.name)(), (c.size)());
}
