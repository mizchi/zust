// `<F>::neg(&self)` in an impl of the operator before the type's own `fn neg(&self)`, as primefield's field macro
// writes it for p256: the inherent fn, not the impl's own; a type parameter's path stays its bound's
use std::ops::{Neg, Sub};

#[derive(Clone, Copy, Debug)]
struct Element(i8);

macro_rules! operators {
    ($name:ty) => {
        impl Neg for $name {
            type Output = $name;
            fn neg(self) -> $name {
                <$name>::neg(&self)
            }
        }
        impl Neg for &$name {
            type Output = $name;
            fn neg(self) -> $name {
                <$name>::neg(self)
            }
        }
        impl Sub for $name {
            type Output = $name;
            fn sub(self, rhs: $name) -> $name {
                <$name>::sub(&self, &rhs)
            }
        }
        impl Sub<&$name> for $name {
            type Output = $name;
            fn sub(self, rhs: &$name) -> $name {
                <$name>::sub(&self, rhs)
            }
        }
    };
}

operators!(Element);

impl Element {
    const fn neg(&self) -> Self {
        Element(-self.0)
    }

    const fn sub(&self, rhs: &Self) -> Self {
        Element(self.0 - rhs.0)
    }
}

trait Name {
    fn name(self) -> &'static str;

    fn twice(self) -> (&'static str, &'static str)
    where
        Self: Copy,
    {
        (<Self>::name(self), Self::name(self))
    }
}

impl Name for Element {
    fn name(self) -> &'static str {
        "trait"
    }
}

impl Element {
    fn name(self) -> u8 {
        7
    }

    fn own(self) -> u8 {
        <Self>::name(self)
    }
}

struct Pair<T>(T, T);

impl<T: Copy + Name> Name for Pair<T> {
    fn name(self) -> &'static str {
        <T>::name(self.0)
    }
}

impl<T: Copy> Pair<T> {
    fn name(&self) -> usize {
        2
    }
}

fn name_of<T: Name>(value: T) -> &'static str {
    <T>::name(value)
}

fn main() {
    let (five, two) = (Element(5), Element(2));
    println!("{:?} {:?} {:?} {:?}", -five, -&two, five - two, five - &Element(1));
    println!("{:?} {:?}", <Element>::neg(&five), <Element as Neg>::neg(two));
    println!("{} {} {}", <Element>::name(five), five.own(), name_of(five));
    println!(
        "{:?} {} {}",
        five.twice(),
        <Pair<Element>>::name(&Pair(five, two)),
        name_of(Pair(five, two))
    );
}
