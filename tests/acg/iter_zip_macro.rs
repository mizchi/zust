struct Bits(Vec<u64>);
impl Bits {
    fn iter(&self) -> impl Iterator<Item = u64> + '_ {
        self.0.iter().map(|x| *x)
    }
}
macro_rules! bit_eq {
    ($name:ident) => {
        impl PartialEq for $name {
            fn eq(&self, other: &Self) -> bool {
                core::iter::zip(self.iter(), other.iter()).all(|(a, b)| a == b)
            }
        }
    };
}
bit_eq!(Bits);
fn main() { println!("{}", Bits(vec![7]) == Bits(vec![7])); }
