mod example {
    use std::fmt::*;
    use std::fmt::Debug;
    fn render(value: &str, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        value.fmt(f)
    }
    pub struct Show;
    impl std::fmt::Display for Show {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            render("text", f)
        }
    }
}
fn main() { println!("{}", example::Show); }
