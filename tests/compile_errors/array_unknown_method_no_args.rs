// A method an array does not have, called with no arguments: an error, not a crash in the index fallback
fn main() {
    let a = [1u8];
    a.frobnicate();
}
