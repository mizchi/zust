mod example {
    use std::fmt::Debug;
    fn render(value: &str, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use std::fmt::Display;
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
