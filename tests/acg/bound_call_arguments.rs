// The arguments of a bound's method where a type has another method of the name: what the inference finds of their
// parts (`PhantomData`'s parameter, an empty `vec!`'s element) reaches the call.
use std::collections::HashMap;
use std::marker::PhantomData;

trait Seed {
    type Value;
    fn value(self) -> Self::Value;
}
impl<T: Default> Seed for PhantomData<T> {
    type Value = T;
    fn value(self) -> T {
        T::default()
    }
}

trait Reader {
    fn width(&self) -> usize;
    fn seed<S: Seed>(&self, seed: S) -> S::Value {
        seed.value()
    }
    fn sum<I: IntoIterator<Item = u16>>(&self, items: I) -> u16 {
        items.into_iter().sum::<u16>() + self.width() as u16
    }
    fn len(&self, map: HashMap<u8, Vec<u8>>) -> usize {
        map.len() + self.width()
    }
    fn map<R>(&self, f: impl FnOnce(&Self) -> R) -> R {
        f(self)
    }
}
impl Reader for u8 {
    fn width(&self) -> usize {
        1
    }
}
impl<T: Reader> Reader for &T {
    fn width(&self) -> usize {
        10 + (**self).width()
    }
}

struct Other;
impl Other {
    fn seed(&self) -> u8 {
        1
    }
    fn sum(&self) -> u8 {
        2
    }
    fn len(&self) -> u8 {
        3
    }
    fn map(&self) -> u8 {
        4
    }
}

fn direct<T: Reader>(t: T) -> (String, Option<u8>, u16, usize, usize) {
    let text: String = t.seed(PhantomData);
    let none: Option<u8> = t.seed(PhantomData);
    let sum = t.sum(match t.width() {
        1 => vec![],
        n => vec![n as u16],
    });
    let len = t.len([(1, vec![])].into_iter().collect());
    (text, none, sum, len, t.map(|t| t.width()))
}

fn bound<T: Reader>(t: T) -> (String, u16, usize) {
    Some(t)
        .map(|t| {
            let text: String = t.seed(PhantomData);
            let sum = t.sum(if t.width() > 1 { vec![] } else { vec![7] });
            (text, sum, t.len(HashMap::new()))
        })
        .unwrap()
}

fn main() {
    println!("{:?} {:?} {:?}", direct(5u8), direct(&5u8), direct(&&5u8));
    println!("{:?} {:?} {:?}", bound(5u8), bound(&5u8), bound(&&5u8));
    println!("{}", Other.seed() + Other.sum() + Other.len() + Other.map());
}
