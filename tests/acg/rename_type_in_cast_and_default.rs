// A name renamed apart by module, in a type's place that reads like a value's: a parenthesized cast target,
// `x as (Word)`, and a bounded generic parameter's default, `<T: Sized = Token>`
mod m {
    pub type Word = u32;
    pub struct Token { pub n: u8 }
    pub struct Wrap<T: Sized = Token>(pub T);
    pub struct Name { pub n: u8 }
    pub trait Get {
        fn get(&self) -> u8;
    }
    #[allow(unused_parens)]
    impl Get for (Name) {
        fn get(&self) -> u8 { self.n }
    }
    #[allow(unused_parens)]
    pub fn f(x: u32) -> u32 { x as (Word) }

    #[allow(unused_parens, non_snake_case)]
    pub fn loop_binding() -> u8 {
        for (Name) in [7u8] {
            return Name;
        }
        0
    }

    #[allow(unused_parens, non_snake_case)]
    pub fn nested_loop_bindings() -> u8 {
        let mut sum = 0;
        for ((Name)) in [Name { n: 2 }.n] {
            sum += Name;
        }
        for (Name @ _) in { [Name { n: 3 }.n] } {
            sum += Name;
        }
        for ((Name), _) in [(5u8, 0)] {
            let typed: Name = Name { n: Name };
            sum += typed.n;
        }
        for Name { n: Name } in [Name { n: 7 }] {
            sum += Name;
        }
        sum
    }

    #[allow(non_snake_case)]
    pub fn scoped_loop_bindings() -> u8 {
        let mut sum = 0;
        for Name in 'iter: { break 'iter [7u8]; } {
            sum += 1 + Name;
            {
                fn Name() -> u8 { 2 }
                sum += Name();
            }
            sum += 1 + Name;
        }
        for Word in [1u32] {
            sum += (0 as Word + Word) as u8;
        }
        sum
    }
}
mod n {
    pub struct Word { pub a: u8 }
    pub struct Token { pub n: u8 }
    pub struct Name { pub n: u8 }
}
fn main() {
    use m::Get;
    let w: m::Wrap = m::Wrap(m::Token { n: 3 });
    println!("{} {} {} {}", m::f(5), w.0.n, n::Word { a: 1 }.a, n::Token { n: 2 }.n);
    assert_eq!(m::Name { n: 8 }.get(), 8);
    assert_eq!(m::nested_loop_bindings(), 17);
    assert_eq!(m::scoped_loop_bindings(), 19);
    println!("{}", m::loop_binding());
}
