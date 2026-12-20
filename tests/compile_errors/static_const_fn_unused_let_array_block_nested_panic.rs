struct S { x: u8 }
const fn make() -> S {
    let _unused = [{ let _inner: [(); 1] = [panic!("boom")]; 1 }];
    S { x: 5 }
}
static V: S = make();
fn main() { println!("{}", V.x); }
