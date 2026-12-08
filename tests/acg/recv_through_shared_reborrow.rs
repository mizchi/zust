// A method call through the shared reference a `&mut` points to borrows what that reference holds, not the
// `&mut` (schemars' `for option in &mut options { *option = d }`): `options` is usable after the loop
struct M { v: Vec<u32>, r: Option<Box<M>> }
impl M {
    fn get_ref(&self) -> Option<&M> { self.r.as_deref() }
}
fn main() {
    let inner = M { v: vec![9], r: None };
    let a = M { v: vec![1], r: Some(Box::new(inner)) };
    let b = M { v: vec![2], r: None };
    let mut options: Vec<&M> = vec![&a, &b];
    for option in &mut options {
        if let Some(d) = option.get_ref() {
            *option = d;
        }
    }
    for o in options { println!("{:?}", o.v); }
}
