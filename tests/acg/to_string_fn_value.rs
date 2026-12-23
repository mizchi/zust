// `X::to_string` / `<X as ToString>::to_string` as a value: std's blanket impl over Display, which has no fn of its own
mod names {
    use std::fmt;
    pub struct Id(pub String);
    impl fmt::Display for Id {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(&self.0)
        }
    }
    pub struct Tag<T>(pub T);
    impl<T: fmt::Display> fmt::Display for Tag<T> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "<{}>", self.0)
        }
    }
    // (an inherent fn of the name, which only the type's own path means)
    pub struct Own;
    impl Own {
        pub fn to_string(&self) -> u8 {
            7
        }
    }
    impl fmt::Display for Own {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("own")
        }
    }
}
use names::*;

struct Named {
    name: fn(&Id) -> String,
}

impl Id {
    fn all(v: &[Self]) -> Vec<String> {
        v.iter().map(Self::to_string).collect()
    }
}

fn displayed<T: std::fmt::Display>(v: Option<&T>) -> String {
    v.map_or_else(|| String::from("none"), T::to_string)
}

fn joined<T: ToString>(v: &[T]) -> String {
    v.iter().map(T::to_string).collect::<Vec<_>>().join("-")
}

fn unsized_too<T: std::fmt::Display + ?Sized>(v: &T) -> usize {
    let f = <T as ToString>::to_string;
    f(v).len()
}

fn main() {
    let id = Id("id".into());
    let f = Id::to_string;
    let p: fn(&Id) -> String = Id::to_string;
    let fs: [fn(&Id) -> String; 2] = [Id::to_string, |_| String::from("other")];
    println!("{} {} {} {}", f(&id), p(&id), fs[0](&id), fs[1](&id));
    println!("{}", (Named { name: Id::to_string }.name)(&id));
    println!("{:?}", Some(&id).map(<Id as ToString>::to_string).map(|s| s.len()));
    println!("{:?}", Some(&Tag(2u8)).map(<Tag<u8> as std::string::ToString>::to_string));
    println!("{}", Tag::<u8>::to_string(&Tag(3)));
    println!("{:?}", Id::all(&[Id("a".into()), Id("b".into())]));
    println!("{} {}", displayed(Some(&2.5)), displayed::<Id>(None));
    println!("{} {}", joined(&[1, 2]), joined(&[id]));
    println!("{} {}", unsized_too("abc"), unsized_too(&12345));
    let (own, std) = (Own::to_string, <Own as ToString>::to_string);
    println!("{} {}", own(&Own), std(&Own));
}
