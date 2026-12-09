//! A closure's result made of what it captures by reference holds that borrow: a result that is made of none of its
//! captures holds nothing the closure borrows (object's `parse_member`), but `|k| if .. { &v[0] } else { &v[1] }`'s does.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
fn main() {
    let mut v = vec![1, 2];
    let mut n = 0usize;
    let first = |k: &mut usize| {
        *k += 1;
        if *k > 0 { &v[0] } else { &v[1] }
    };
    let r = first(&mut n);
    v.push(3); //~ ERROR E0502
    println!("{r}");
}
