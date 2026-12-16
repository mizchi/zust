#[derive(Clone, Copy)]
struct Flag(u8);

impl From<Flag> for bool {
    fn from(flag: Flag) -> Self {
        flag.0 != 0
    }
}

impl From<Flag> for u8 {
    fn from(flag: Flag) -> Self {
        u8::from(bool::from(flag))
    }
}

impl PartialEq for Flag {
    fn eq(&self, other: &Self) -> bool {
        bool::from(*self).eq(&(*other).into())
    }
}

impl PartialEq<bool> for Flag {
    fn eq(&self, other: &bool) -> bool {
        bool::from(*self).eq(other)
    }
}

fn main() {
    println!("{} {} {}", Flag(1) == Flag(2), Flag(0) == true, Flag(1) == Flag(0));
}
