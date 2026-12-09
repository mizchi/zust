// `v.extend([..])` with an array of values that need drop: its elements keep what the type inference gave them, an
// `.into()` to the Vec's element type (cc's `cmd.args.extend([OsString::from("-isystem"), path.join("x").into()])`)
use std::ffi::OsString;
use std::path::Path;

struct D(u32);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn main() {
    let sdk = Path::new("/sdk");
    let mut args: Vec<OsString> = Vec::new();
    args.extend([OsString::from("-isystem"), sdk.join("usr/include").into()]);
    let mut v: Vec<String> = vec![];
    v.extend([String::from("-i"), "x".into()]);
    println!("{:?} {:?}", args, v);
    let mut d = vec![D(0)];
    d.extend([D(1), D(2)]);
    println!("{}", d.len());
}
