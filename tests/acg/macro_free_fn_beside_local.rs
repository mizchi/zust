// A free fn a macro declares beside a nested block's local of its name: the fn and its calls are renamed alike, and
// a method keeps its name beside a `let` of it (#479 review)
struct Acc(u32);
impl Acc {
    fn add(&mut self, n: u32) { self.0 += n; }
}
macro_rules! m {
    () => {{
        fn helper() -> u8 { 9 }
        {
            let helper = 3;
            println!("{}", helper);
        }
        helper()
    }};
}
macro_rules! with_method {
    ($t:ident) => {
        impl $t {
            fn total(&self) -> u32 {
                let total = self.0 * 2;
                total
            }
        }
    };
}
with_method!(Acc);
fn main() {
    let mut a = Acc(1);
    a.add(4);
    println!("{} {}", m!(), a.total());
}
