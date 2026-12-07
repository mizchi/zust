mod attributes {
    pub struct From(pub u32);

    pub fn value() -> From {
        From(21)
    }
}

mod conversion {
    pub struct Value(pub u32);

    impl From<u32> for Value {
        fn from(value: u32) -> Self {
            Self(value * 2)
        }
    }
}

fn main() {
    let attr: attributes::From = attributes::value();
    println!("{}", conversion::Value::from(attr.0).0);
}
