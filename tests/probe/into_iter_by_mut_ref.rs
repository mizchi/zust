// `into_iter()` of a `&mut I`, I an iterator with no into_iter of its own: std's `impl<I: Iterator> IntoIterator for
// I` with `&mut I` for I, which gives the reference itself. So a generic `I: IntoIterator` fn given `&mut it`
// advances the caller's iterator, not a copy of it (#313's `I::IntoIter` of `&mut I`). And a program's Copy type with
// an inherent `into_iter(self)` beside `iter_mut(&mut self)`: `(&mut v).into_iter()` is its own into_iter of a copy,
// as only the prelude's collections have a `&mut` IntoIterator that is their iter_mut. The by-value methods of a
// `&mut I` (`take`, `sum`, `count` ..) are those of std's `impl Iterator for &mut I`: they advance what it points to
#[derive(Clone, Copy)]
struct Counter {
    n: u32,
}

impl Iterator for Counter {
    type Item = u32;
    fn next(&mut self) -> Option<u32> {
        if self.n < 10 {
            self.n += 1;
            Some(self.n)
        } else {
            None
        }
    }
}

fn first<I: IntoIterator>(i: I) -> Option<I::Item> {
    i.into_iter().next()
}

fn iter_of<I: IntoIterator>(i: I) -> I::IntoIter {
    i.into_iter()
}

fn sum_two<I: IntoIterator<Item = u32>>(i: I) -> u32 {
    let mut it = i.into_iter();
    it.next().unwrap_or(0) + it.next().unwrap_or(0)
}

fn drain_all<I>(i: I) -> usize
where
    I: IntoIterator,
{
    i.into_iter().count()
}

fn total<I: IntoIterator<Item = u32>>(i: I) -> u32 {
    i.into_iter().sum()
}

fn firsts<I: IntoIterator<Item = u32>>(i: I) -> Vec<u32> {
    i.into_iter().map(|x: u32| x * 10).take(2).collect()
}

#[derive(Clone, Copy)]
struct Value {
    v: u32,
}

impl Value {
    fn into_iter(self) -> u32 {
        1 + self.v
    }
    fn iter_mut(&mut self) -> u32 {
        2 + self.v
    }
}

fn main() {
    // (the caller's counter advances)
    let mut c = Counter { n: 0 };
    println!("{:?} {:?} {}", first(&mut c), first(&mut c), c.n);
    println!("{} {}", sum_two(&mut c), c.n);
    {
        let it = iter_of(&mut c);
        println!("{:?}", it.next());
    }
    println!("{}", c.n);
    // (by value, a copy advances and the caller's stays)
    println!("{:?} {}", first(c), c.n);
    // (outside a generic fn too: `r.into_iter()` of a `&mut Counter` is r)
    let r = &mut c;
    let it = r.into_iter();
    println!("{:?}", it.next());
    println!("{}", c.n);
    let mut c2 = Counter { n: 7 };
    for x in iter_of(&mut c2) {
        print!("{} ", x);
    }
    println!("{}", c2.n);
    let mut c3 = Counter { n: 0 };
    println!("{:?} {}", firsts(&mut c3), c3.n);
    println!("{} {}", total(&mut c3), c3.n);
    // (the by-value methods of a `&mut I` itself: by_ref, and a `&mut self` of its own)
    let mut c4 = Counter { n: 0 };
    println!("{}", c4.by_ref().take(3).count());
    let v4: Vec<u32> = c4.by_ref().filter(|x| x % 2 == 0).take(2).collect();
    println!("{:?} {}", v4, c4.n);
    let r4 = &mut c4;
    println!("{:?} {}", r4.skip(1).next(), c4.n);
    let mut c5 = Counter { n: 0 };
    let t5 = c5.by_ref().take(2);
    println!("{}", t5.count());
    println!("{}", c5.n);

    // (a Range and a slice iterator through `&mut`)
    let mut rg = 0u8..5;
    println!("{:?}", first(&mut rg));
    println!("{:?}", rg);
    println!("{}", drain_all(&mut rg));
    println!("{:?}", rg);
    let mut rg2 = 0u8..10;
    let evens: Vec<u8> = rg2.by_ref().step_by(2).take(2).collect();
    println!("{:?} {:?}", evens, rg2);
    let xs = [1u16, 2, 3];
    let mut si = xs.iter();
    println!("{:?} {}", first(&mut si), si.len());
    println!("{:?} {}", si.by_ref().copied().next(), si.len());

    // (the program's own into_iter of a copy, not its iter_mut)
    let mut value = Value { v: 0 };
    println!("{}", (&mut value).into_iter());
    let rv = &mut value;
    println!("{}", rv.into_iter());
    println!("{}", value.iter_mut());
    // (the prelude's `&mut Vec<T>`: its iter_mut)
    let mut v = vec![1u32, 2];
    for x in (&mut v).into_iter() {
        *x += 10;
    }
    println!("{:?}", v);
}
