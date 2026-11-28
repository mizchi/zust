// Drop flags of the parts a partial move splits a local into (CodeRabbit on #224):
// - a whole move after a field was moved out and assigned again, `let q @ _ = p;`, takes the parts' flags too;
// - an assignment to a field inside a part that has a `Drop` of its own drops the old field and keeps the part owned,
//   in a loop too;
// - a variant a `match` in an `if`'s then branch finds is known on that path only, not in the else branch.
#![allow(unused_mut, dead_code)]
struct D(u8);
impl Drop for D {
    fn drop(&mut self) {
        println!("drop D{}", self.0)
    }
}
struct S(u8);
impl Drop for S {
    fn drop(&mut self) {
        println!("drop S{}", self.0)
    }
}
struct W {
    s: S,
}
impl Drop for W {
    fn drop(&mut self) {
        println!("drop W(s={})", self.s.0)
    }
}
enum E {
    A(S, S),
    B(S, S),
}
fn whole_after_parts() {
    let mut p = (D(1), D(2));
    let (a, _) = p;
    p.0 = D(3);
    let q @ _ = p;
    drop(q);
    drop(a);
    println!("whole_after_parts end");
}
fn field_of_a_drop_part() {
    let mut x = (W { s: S(1) }, S(2));
    match x {
        (_, y) => drop(y),
    }
    x.0.s = S(3);
    println!("field_of_a_drop_part end");
}
fn field_of_a_drop_part_in_a_loop() {
    let mut x = (W { s: S(1) }, S(2));
    drop(x.1);
    for i in 0..2 {
        x.0.s = S(10 + i);
    }
    println!("field_of_a_drop_part_in_a_loop end");
}
fn variant_known_in_then_only(c: Option<()>) {
    let mut e = E::B(S(1), S(2));
    if let Some(()) = c {
        match e {
            E::A(..) => {}
            E::B(..) => return,
        }
    } else {
        match e {
            E::B(first, _) => drop(first),
            E::A(..) => {}
        }
    }
    println!("variant_known_in_then_only end");
}
fn main() {
    whole_after_parts();
    field_of_a_drop_part();
    field_of_a_drop_part_in_a_loop();
    variant_known_in_then_only(None);
    variant_known_in_then_only(Some(()));
}
