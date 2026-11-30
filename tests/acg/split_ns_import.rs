// A module's fn and the struct it re-exports under one name (syn's `mod ident`): a type's place names the struct,
// a call the fn
mod pm {
    pub struct Ident {
        pub n: u8,
    }
    impl PartialEq<str> for Ident {
        fn eq(&self, o: &str) -> bool {
            o.len() == self.n as usize
        }
    }
}
mod ident {
    pub use crate::pm::Ident;
    #[allow(non_snake_case)]
    pub fn Ident(x: u8) -> Ident {
        crate::pm::Ident { n: x }
    }
}
mod path {
    use crate::ident::Ident;
    pub struct Pth {
        pub id: Option<(Ident, u8)>,
    }
    impl Pth {
        pub fn new(n: u8) -> Pth {
            Pth { id: Some((Ident(n), 0)) }
        }
        pub fn get_ident(&self) -> Option<&Ident> {
            self.id.as_ref().map(|p| &p.0)
        }
        pub fn is_ident<I>(&self, ident: &I) -> bool
        where
            I: ?Sized,
            Ident: PartialEq<I>,
        {
            match self.get_ident() {
                Some(id) => id == ident,
                None => false,
            }
        }
    }
}
fn main() {
    let p = path::Pth::new(2);
    println!("{} {}", p.is_ident("ab"), p.is_ident("abc"));
    let q = path::Pth { id: None };
    println!("{}", q.is_ident("ab"));
}
