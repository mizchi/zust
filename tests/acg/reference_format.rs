use std::fmt::{Debug, Formatter};

struct Label(u32);

impl Debug for &Label {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        write!(f, "label({})", self.0)
    }
}

enum Data<'a> {
    Text(&'a str),
    Owned(String),
}

impl<'a> Data<'a> {
    fn get<'b: 'a>(&'b self) -> &'a str {
        match &self {
            Self::Text(x) => x,
            Self::Owned(x) => &x,
        }
    }
}

fn main() {
    println!("{:?}", &Label(37));
    println!("{}", Data::Text("borrowed").get());
    println!("{}", Data::Owned(String::from("owned")).get());
}
