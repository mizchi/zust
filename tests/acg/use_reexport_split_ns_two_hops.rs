// A name a module imports from the root's re-export of another module's `pub use` of a struct beside a fn of
// the name there (syn's `use crate::{Ident}` of `pub use crate::ident::Ident;`, proc_macro2's struct and syn's
// `fn Ident`): the struct in a type's place, the fn in a call
mod pm {
    #[derive(Debug, Clone)]
    pub struct Ident {
        pub s: String,
    }
    impl Ident {
        pub fn new(s: &str) -> Ident {
            Ident { s: s.to_string() }
        }
    }
}
mod ident {
    pub use crate::pm::Ident;
    #[allow(non_snake_case)]
    pub fn Ident(n: u8) -> Ident {
        Ident::new(&format!("id{n}"))
    }
}
pub use crate::ident::Ident;
mod pq {
    use crate::Ident;
    pub fn make(named: bool) -> Option<Ident> {
        let ident: Option<Ident>;
        if named {
            ident = Some(Ident::new("x"));
        } else {
            ident = None;
        }
        ident
    }
    pub fn by_fn() -> Ident {
        Ident(3)
    }
}
fn main() {
    println!("{:?} {:?} {:?}", pq::make(true), pq::make(false), pq::by_fn());
}
