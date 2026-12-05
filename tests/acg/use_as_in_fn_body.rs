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
// (a local of the alias's name or of the item's shadows them: `let imported` is that local, not `value`)
fn value() -> u8 {
    1
}
fn shadowed() -> u8 {
    use value as imported;
    let before = imported();
    let value = 2u8;
    let imported = 3u8;
    before * 100 + value + imported
}
fn main() {
    println!("{}", shadowed());
    println!("{} {}", show(Kind::A), show(Kind::B));
    println!("{} {}", m::show(m::Kind::A), m::show(m::Kind::B));
    println!("{} {}", m::S(m::Kind::A).show(), m::S(m::Kind::B).show());
}
