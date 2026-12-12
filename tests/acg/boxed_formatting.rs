use std::fmt::{self, Debug, Display, Formatter};

#[derive(Debug)]
struct Info(u32);

struct Report(Box<Info>);

impl Debug for Report {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

struct Label;

impl Label {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("inherent")
    }
}

impl Display for Label {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("display")
    }
}

impl Debug for Label {
    fn fmt(&self, _: &mut Formatter<'_>) -> fmt::Result {
        Err(fmt::Error)
    }
}

struct Labels(Box<Label>);

impl Display for Labels {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let boxed = &&self.0;
        Display::fmt(boxed, f)
    }
}

impl Debug for Labels {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        assert!(Debug::fmt(&self.0, f).is_err());
        self.0.as_ref().fmt(f)
    }
}

fn main() {
    println!("{:?}", Report(Box::new(Info(42))));
    let labels = Labels(Box::new(Label));
    println!("{} {:?}", labels, labels);
}
