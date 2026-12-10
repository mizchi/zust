// A value path no reading of zustc's answers is named in the error, as rustc's E0425 / E0599 name theirs (#265): it
// was "cannot find value (unsupported path)". A constant's name a primitive does not have is rustc 1.97's E0599: "no
// associated function or constant named `NOPE` found for type `u32` in the current scope"
fn main() {
    let x: u32 = u32::NOPE;
    println!("{x}");
}
