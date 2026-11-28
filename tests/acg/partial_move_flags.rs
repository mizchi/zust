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
struct V {
    s: S,
}
enum F {
    A(S, S),
    B,
}
// (a field reached through a Box a part owns: dropped on the overwrite under that part's flag)
fn box_field_overwrite() {
    let mut x = (Box::new(V { s: S(1) }), S(2));
    drop(x.1);
    x.0.s = S(3);
    println!("box_field_overwrite end");
}
// (a field of a part with its own Drop, after a move on one path only: dropped on the overwrite on both)
fn conditional_move_then_overwrite(c: bool) {
    let mut x = (W { s: S(1) }, S(2));
    if c {
        drop(x.1);
    }
    x.0.s = S(3);
    println!("conditional_move_then_overwrite end {c}");
}
// (a variant a match in an earlier arm found is not known in the next arm)
fn nested_match_in_an_earlier_arm() {
    let e = E::B(S(1), S(2));
    match e {
        E::A(..) => match e {
            E::A(..) => {}
            E::B(..) => return,
        },
        E::B(x, _) => drop(x),
    }
    println!("nested_match_in_an_earlier_arm end");
}
// (an `if let` or-pattern that moves out of a local: only the alternative that matched moves, of its variant)
fn if_let_or_moves(k: u8) {
    let p = (if k == 0 { F::A(S(4), S(5)) } else { F::B }, S(6), k);
    if let (F::A(x, _), _, 0) | (_, x, 1) = p {
        drop(x);
    }
    println!("if_let_or_moves end {k}");
}
// (an or-pattern of 2^18 alternatives that moves out of a local: not expanded, built at once)
fn many_alternatives() {
    let p = (true, true, true, true, true, true, (true, true, true, true, true, true, (true, true, true, true, true, true, S(7))));
    match p {
        (true | false, true | false, true | false, true | false, true | false, true | false, (true | false, true | false, true | false, true | false, true | false, true | false, (true | false, true | false, true | false, true | false, true | false, true | false, x))) => {
            drop(x);
        }
    }
    println!("many_alternatives end");
}
fn main() {
    box_field_overwrite();
    conditional_move_then_overwrite(false);
    conditional_move_then_overwrite(true);
    nested_match_in_an_earlier_arm();
    if_let_or_moves(0);
    if_let_or_moves(1);
    many_alternatives();
    whole_after_parts();
    field_of_a_drop_part();
    field_of_a_drop_part_in_a_loop();
    variant_known_in_then_only(None);
    variant_known_in_then_only(Some(()));
}
