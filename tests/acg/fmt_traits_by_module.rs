use std::fmt;

#[derive(Clone, Debug)]
struct Summary<I>(I);

impl<I: Iterator<Item = u8> + Clone> fmt::Display for Summary<I> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut remaining = self.0.clone();
        write!(f, "first: {}", remaining.next().unwrap())
    }
}

mod display {
    use super::Summary;
    use std::fmt::{self, Display};

    pub struct Render;

    impl fmt::Display for Render {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            render(f)
        }
    }

    fn render(f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Summary([7_u8, 9].into_iter()).fmt(f)
    }
}

mod debug {
    use super::Summary;
    use std::fmt::{self, Debug};

    pub struct Render;

    impl fmt::Display for Render {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            render(f)
        }
    }

    fn render(f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = Summary([7_u8, 9].into_iter());
        s.fmt(f)
    }
}

fn main() {
    println!("{}", display::Render);
    println!("{}", debug::Render);
}
