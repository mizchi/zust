use std::collections::HashSet;
fn takes<E: Extend<u16>>(_: E) {}
fn main() {
    takes(HashSet::<u8>::new());
}
