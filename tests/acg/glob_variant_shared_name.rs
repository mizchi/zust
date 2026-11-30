// A block's `use E::*;` beside another block's glob of an enum with variants of the same names (convert_case's
// `Boundary::Custom` and `Pattern::Custom`): in each block, the name is its own glob's variant
#[derive(Clone, Copy, Debug)]
pub enum Boundary { Custom { len: usize }, Hyphen, Lower }
impl Boundary {
    pub fn len(self) -> usize {
        use Boundary::*;
        match self {
            Hyphen | Lower => 1,
            Custom { len } => len,
        }
    }
    pub fn all() -> [Boundary; 3] {
        use Boundary::*;
        [Hyphen, Lower, Custom { len: 7 }]
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Pattern { Lower, Upper, Custom(fn(&[&str]) -> usize) }
impl Pattern {
    pub fn n(self, s: &[&str]) -> usize {
        use Pattern::*;
        match self {
            Lower => 0,
            Upper => 100,
            Custom(f) => f(s),
        }
    }
    pub fn nested(self) -> &'static str {
        use Pattern::*;
        let inner = {
            use Boundary::*;
            matches!(Boundary::Lower, Lower)
        };
        match (self, inner) {
            (Lower, true) => "lower",
            (Upper, _) => "upper",
            _ => "other",
        }
    }
}
fn two(s: &[&str]) -> usize { s.len() + 1 }
fn main() {
    println!("{} {} {}", Boundary::Hyphen.len(), Boundary::Lower.len(), Boundary::Custom { len: 4 }.len());
    println!("{:?}", Boundary::all());
    println!("{} {} {}", Pattern::Lower.n(&[]), Pattern::Upper.n(&[]), Pattern::Custom(two).n(&["a"]));
    println!("{} {}", Pattern::Lower.nested(), Pattern::Custom(two).nested());
}
