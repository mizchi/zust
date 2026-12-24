mod pm2 {
    #[derive(Debug, Clone)]
    pub struct Ident { pub s: String }
}
mod syn {
    mod ident {
        pub use crate::pm2::Ident;
        #[allow(non_snake_case)]
        pub fn Ident(marker: u8) -> Ident {
            Ident { s: format!("m{marker}") }
        }
    }
    pub use self::ident::Ident;
}

fn outer() -> String {
    use syn::Ident;
    #[derive(Debug)]
    struct Builtin {
        name: Ident,
    }
    let b = Builtin { name: crate::pm2::Ident { s: "x".to_string() } };
    format!("{:?} {:?}", b, Ident(3))
}

fn main() {
    println!("{}", outer());
}
