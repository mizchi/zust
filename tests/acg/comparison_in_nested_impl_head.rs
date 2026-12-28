// A `<` in the brackets of an impl's where clause is a comparison: the impl of a nested struct, in a method's body
struct Outer(u8);
impl Outer {
    fn run() -> Outer {
        fn helper() -> Outer {
            struct Inner;
            impl Inner where [(); (1 < 2) as usize]: Sized {}
            Self(7)
        }
        helper()
    }
}
fn main() { println!("{}", Outer::run().0); }
