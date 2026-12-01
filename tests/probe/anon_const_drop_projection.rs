struct Holder<T> { list: Vec<T> }

// Macro expansion places the local type, its uses and Drop on one line.
macro_rules! project {
    () => { const _: () = { struct Projection<'p, T> { list: &'p mut Vec<T> } impl<T> Holder<T> { fn project(&mut self) -> Projection<'_, T> { Projection { list: &mut self.list } } } impl<T> Drop for Holder<T> { fn drop(&mut self) { println!("drop {}", self.project().list.len()); } } }; };
}
project!();

struct Other(u8);
// The same local name in a second const denotes a different type, with the impls reversed.
const _: () = { struct Projection(u8); impl Drop for Other { fn drop(&mut self) { println!("other {}", self.project().0); } } impl Other { fn project(&self) -> Projection { Projection(self.0) } } };

struct Tag;
const _: () = { const VALUE: u8 = 7; fn value() -> u8 { VALUE } impl Tag { fn get() -> u8 { value() } } };

fn main() {
    let mut h = Holder { list: vec![1u8, 2] };
    h.project().list.push(3);
    drop(h);
    drop(Other(4));
    println!("tag {}", Tag::get());
    println!("end");
}
