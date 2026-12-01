use std::collections::HashMap;
fn takes<'a, E: Extend<(&'a u8, &'a String)>>(_: E) {}
fn main() {
    takes(HashMap::<u8, String>::new());
}
