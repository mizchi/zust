use std::cell::Cell;
use std::pin::Pin;
struct State { metadata: Pin<Box<[Cell<u32>; 7]>> }
impl State {
    fn store(&self, n: u32) {
        unsafe { self.metadata.get_unchecked(1usize + 1) }.set(n);
    }
    fn write(&self, value: bool) {
        unsafe {
            self.metadata.get_unchecked(0).set(if value {
                self.metadata.get_unchecked(0).get() | (1 << 1usize)
            } else {
                self.metadata.get_unchecked(0).get() & !(1 << 1usize)
            });
        }
    }
    fn read(&self) -> u32 {
        unsafe { self.metadata.get_unchecked(2) }.get()
    }
}
fn main() {
    let state = State { metadata: Box::pin(Default::default()) };
    state.store(17);
    println!("{}", state.read());

    state.write(true);
    println!("{}", state.metadata[0].get());
    state.write(false);
    println!("{}", state.metadata[0].get());

    let mut nums = Box::new([1, 2, 3]);
    unsafe { *nums.get_unchecked_mut(1) += 4; }
    let pinned = Pin::new(&*nums);
    println!("{} {}", unsafe { *nums.get_unchecked(1) }, unsafe { *pinned.get_unchecked(1) });
    let mut boxed = Box::pin([5, 6, 7]);
    unsafe { *boxed.get_unchecked_mut(1) += 4; }
    println!("{}", boxed[1]);
}
