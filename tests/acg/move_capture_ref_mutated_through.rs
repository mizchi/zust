// Mutation through a reference a `move` closure holds by value needs no `mut` on the binding (issue 1392)
fn main() {
    let mut t = 1;
    let mut u = 2;
    let r = &mut t;
    let mut f = move || { *r += 1; let q = &mut *r; *q += 1; };
    f();
    let s = &mut u;
    let mut g = move || { s.clone_from(&&mut 5); };
    g();
    let v = &mut vec![1];
    let mut h = move || { v.push(2); };
    h();
    println!("{} {}", t, u);
}
