use std::marker::PhantomData;

#[derive(Clone, Copy)]
struct Acc<T>(u32, PhantomData<T>);

impl<T> Acc<T> {
    fn plus(self, n: u32) -> Self {
        Self(self.0 + n, PhantomData)
    }

    fn bump(&mut self, n: u32)
    where
        Acc<T>: Copy,
    {
        *self = self.plus(n);
    }
}

struct Lane(u32);

impl From<u8> for Lane {
    fn from(n: u8) -> Self {
        Self(u32::from(n))
    }
}

impl From<u16> for Lane {
    fn from(n: u16) -> Self {
        Self(u32::from(n) + 100)
    }
}

struct Pair<T>([T; 2]);

impl<T: Copy> From<Pair<T>> for [Lane; 2]
where
    Lane: From<T>,
{
    fn from(pair: Pair<T>) -> Self {
        [pair.0[0].into(), pair.0[1].into()]
    }
}

fn main() {
    let mut acc: Acc<u32> = Acc(1, PhantomData);
    acc.bump(7);
    let [a, b] = <[Lane; 2]>::from(Pair([5u8, 9]));
    let [c, d] = <[Lane; 2]>::from(Pair([5u16, 9]));
    println!("{} {} {} {} {}", acc.0, a.0, b.0, c.0, d.0);
}
