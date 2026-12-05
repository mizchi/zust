// `use Name as Alias;` in a fn's body, of a name of the scope around it (tokio's `use TryCurrentErrorKind as E;`):
// at the crate root, in a module, in a method of an impl
enum Kind {
    A,
    B,
}
fn show(k: Kind) -> &'static str {
    use Kind as E;
    match k {
        E::A => "a",
        E::B => "b",
    }
}
mod m {
    pub enum Kind {
        A,
        B,
    }
    pub fn show(k: Kind) -> &'static str {
        use Kind as E;
        match k {
            E::A => "ma",
            E::B => "mb",
        }
    }
    pub struct S(pub Kind);
    impl S {
        pub fn show(&self) -> &'static str {
            use Kind as K;
            match self.0 {
                K::A => "sa",
                K::B => "sb",
            }
        }
    }
}
fn main() {
    println!("{} {}", show(Kind::A), show(Kind::B));
    println!("{} {}", m::show(m::Kind::A), m::show(m::Kind::B));
    println!("{} {}", m::S(m::Kind::A).show(), m::S(m::Kind::B).show());
}
