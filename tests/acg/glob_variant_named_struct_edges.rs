// Where a glob's unit variant does not take the name of a struct with named fields: a struct pattern destructures the
// struct, a fn of the name is the fn, and a variant of an enum no `use` names leaves a `let` of the name a binding
#![allow(dead_code, non_snake_case, non_upper_case_globals)]
enum E { Acquire, Grant, Other }
use E::*;
struct Acquire { n: u8 }
struct Grant { g: u8 }
fn Grant() -> u8 { 7 }
enum F { Hold, Spare }
struct Hold { h: u8 }
fn main() {
    let x = Acquire { n: 4 };
    let Acquire { n } = x;
    let e = Acquire;
    let Grant { g } = Grant { g: 2 };
    let Hold = 9u8;
    let _ = Hold { h: 1 }.h;
    println!("{} {} {} {} {}", n, matches!(e, E::Acquire), Grant(), g, Hold);
}
