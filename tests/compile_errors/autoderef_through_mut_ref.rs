// A shared slice through `&&mut [T]` is borrowed for no longer than the outer reference (rustc's E0515)
fn f<'a>(v: Vec<&'a mut [u8]>) -> &'a [u8] {
    let t = &v[0];
    let x = t.trim_ascii();
    x
}

fn main() {
    f(vec![]);
}
