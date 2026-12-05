// Where a glob's unit variant does not take the name of a struct with named fields: a struct pattern destructures the
// struct, a fn of the name is the fn, and a variant no `use` brings in leaves a `let` of the name a binding (also where a
// `use` imports another variant of its enum)
#![allow(dead_code, non_snake_case, non_upper_case_globals)]
enum E { Acquire, Grant, Other }
use E::*;
struct Acquire { n: u8 }
struct Grant { g: u8 }
fn Grant() -> u8 { 7 }
enum F { Hold, Spare }
struct Hold { h: u8 }
enum G { Keep, Pass }
use G::Pass;
struct Keep { k: u8 }
fn main() {
    let x = Acquire { n: 4 };
    let Acquire { n } = x;
    let e = Acquire;
    let Grant { g } = Grant { g: 2 };
    let Hold = 9u8;
    let _ = Hold { h: 1 }.h;
    let Keep = 5u8;
    let _ = Keep { k: 1 }.k;
    println!("{} {} {} {} {} {} {}", n, matches!(e, E::Acquire), Grant(), g, Hold, Keep, matches!(Pass, G::Pass));
}
