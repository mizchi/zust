use std::cell::Cell;
struct Context { #[cfg(any())] thread_id: u8, other: Cell<u8> }
thread_local! {
    static CONTEXT: Context = const { Context { #[cfg(any())] thread_id: 1, other: Cell::new(4) } };
    #[cfg(any())]
    static GONE: u8 = missing();
}
fn main() { CONTEXT.with(|c| c.other.set(c.other.get() + 1)); println!("{}", CONTEXT.with(|c| c.other.get())); }
