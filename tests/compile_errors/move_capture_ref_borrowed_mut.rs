// `&mut r` of a reference a `move` closure holds by value, `r` not declared `mut`: E0596 as in rustc (issue 1392)
fn main() {
    let mut t = (Some(1), Some(2));
    let r = &mut t;
    let f = move || {
        let (a, ..) = &mut r;
        a.take().expect("x")
    };
    let mut f = f;
    println!("{}", f());
}
