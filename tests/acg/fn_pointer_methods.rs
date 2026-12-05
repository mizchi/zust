trait Run {
    fn run(&self) -> u32;
    fn mutable(&mut self) -> u32;
    fn once(self) -> u32;
}

impl<F: FnMut() -> u32 + Fn() -> u32> Run for F {
    fn run(&self) -> u32 { self() }
    fn mutable(&mut self) -> u32 { self() + 3 }
    fn once(self) -> u32 { self() + 10 }
}

trait Change {
    fn change(&mut self);
    fn read(&self) -> u32;
    fn take(self) -> u32;
}

impl Change for fn() -> u32 {
    fn change(&mut self) { *self = eight; }
    fn read(&self) -> u32 { self() }
    fn take(self) -> u32 { self() }
}

fn one() -> u32 { 1 }
fn eight() -> u32 { 8 }

fn read_generic<T: Change>(p: &&T) -> u32 { p.read() }

fn main() {
    let mut item = one;
    assert_eq!(one.run(), 1);
    assert_eq!(item.mutable(), 4);
    assert_eq!((&mut item).mutable(), 4);
    assert_eq!(item.once(), 11);

    let mut ptr: fn() -> u32 = one;
    assert_eq!(ptr.run(), 1);
    assert_eq!(ptr.mutable(), 4);
    assert_eq!((&mut ptr).mutable(), 4);
    assert_eq!(ptr.once(), 11);

    assert_eq!(read_generic(&&ptr), 1);
    ptr.change();
    assert_eq!((&ptr).read(), 8);
    assert_eq!((&ptr).take(), 8);
    assert_eq!(ptr.take(), 8);
}
