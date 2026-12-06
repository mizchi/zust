// A variant a glob brings in, used as a constructor, where another module's enum has a variant of the same name.
mod options {
    pub enum DefaultExpression {
        Inherit,
        Explicit(u32),
        Trait,
    }
    pub fn f(d: &DefaultExpression) -> u32 {
        match d {
            DefaultExpression::Explicit(v) => *v,
            DefaultExpression::Inherit => 1,
            DefaultExpression::Trait => 2,
        }
    }
}

mod over_ride {
    use self::Override::*;

    pub enum Override<T> {
        Inherit,
        Explicit(T),
    }

    impl<T> Override<T> {
        pub fn as_ref(&self) -> Override<&T> {
            match *self {
                Inherit => Inherit,
                Explicit(ref val) => Explicit(val),
            }
        }
        pub fn get(self) -> Option<T> {
            match self {
                Explicit(v) => Some(v),
                Inherit => None,
            }
        }
    }
}

fn main() {
    let o = over_ride::Override::Explicit(4);
    println!("{:?}", o.as_ref().get());
    println!("{:?}", over_ride::Override::<u8>::Inherit.get());
    println!("{}", options::f(&options::DefaultExpression::Explicit(7)));
    println!("{}", options::f(&options::DefaultExpression::Trait));
}
