use std::any::TypeId;
struct Entry {
    id: fn() -> TypeId,
    name: fn() -> &'static str,
}
impl Entry {
    const fn of<T: ?Sized + 'static>() -> Self {
        Self {
            id: std::any::TypeId::of::<T>,
            name: std::any::type_name::<T>,
        }
    }
}
const VAL: Entry = Entry::of::<u32>();
fn main() {
    let a = VAL;
    let b = Entry::of::<str>();
    let id: fn() -> TypeId = TypeId::of::<usize>;
    let name = core::any::type_name::<usize>;
    println!("{} {}", id() == TypeId::of::<usize>(), name());
    println!(
        "{} {} {} {}",
        (a.id)() == TypeId::of::<u32>(),
        (a.id)() != (b.id)(),
        (a.name)(),
        (b.name)()
    );
}
