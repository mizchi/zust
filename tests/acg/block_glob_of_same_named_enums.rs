// A fn's `use self::E::*;` in each of two modules whose enums share their name and a variant's (regex-automata's
// dense and onepass BuildErrorKind with TooManyStates): each module's variants are its own enum's
#![allow(dead_code)]
mod dense {
    #[derive(Debug)]
    pub enum BuildErrorKind {
        NFA(u8),
        TooManyStates,
        TooManyStartStates,
    }
    pub fn limit(k: &BuildErrorKind) -> bool {
        use self::BuildErrorKind::*;
        match *k {
            NFA(_) => false,
            TooManyStates | TooManyStartStates => true,
        }
    }
}
mod onepass {
    #[derive(Debug)]
    pub enum BuildErrorKind {
        NFA(u8),
        TooManyStates { limit: u64 },
    }
    pub fn show(k: &BuildErrorKind) -> String {
        use self::BuildErrorKind::*;
        match *k {
            NFA(n) => format!("nfa {n}"),
            TooManyStates { limit } => format!("limit {limit}"),
        }
    }
}
fn main() {
    println!("{} {} {}", dense::limit(&dense::BuildErrorKind::TooManyStates), dense::limit(&dense::BuildErrorKind::NFA(1)), onepass::show(&onepass::BuildErrorKind::TooManyStates { limit: 3 }));
}
