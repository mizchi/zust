struct Holder;
const _: () = { struct Hidden; impl Holder { fn local(&self) -> Hidden { Hidden } } };
fn main() { let _ = Hidden; }
