// A struct or tuple-struct pattern names the variant a fn's `use E::*` brings in over a type of that name the
// module imports (regex-automata's DeserializeErrorKind::PatternID, regex-syntax's HirKind::Look), also where
// another module has a type of that name
mod prim {
    #[derive(Debug, Clone, Copy)]
    pub struct PatternID(pub u32);
    #[derive(Debug, Clone, Copy)]
    pub struct Look(pub u8);
}
mod other {
    #[derive(Debug)]
    pub struct PatternID(#[allow(dead_code)] pub &'static str);
    #[derive(Debug)]
    pub struct Look;
}
mod wire {
    use crate::prim::{Look, PatternID};
    #[derive(Debug)]
    pub enum Kind {
        Generic { msg: &'static str },
        PatternID { err: u32, what: &'static str },
        Look(Look),
    }
    pub fn show(k: &Kind) -> String {
        use self::Kind::*;
        match *k {
            Generic { msg } => format!("generic {msg}"),
            PatternID { ref err, what } => format!("pattern {err} {what}"),
            Look(ref l) => format!("look {}", l.0),
        }
    }
    pub fn make(p: PatternID) -> Kind {
        Kind::PatternID { err: p.0, what: "w" }
    }
}
use prim::{Look, PatternID};
fn main() {
    let p = PatternID(3);
    println!("{} {} {} {:?} {:?} {:?}", wire::show(&wire::Kind::Generic { msg: "m" }), wire::show(&wire::make(p)), wire::show(&wire::Kind::Look(Look(4))), p, other::PatternID("o"), other::Look);
}
