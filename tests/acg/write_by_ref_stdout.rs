use std::io::{Write, stdout};
fn main() {
    stdout().by_ref().write_all(b"ok\n").unwrap();
}
