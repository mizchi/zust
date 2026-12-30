// Adapters and by-value methods of Iterator through a `&mut Box<dyn Iterator>`: std's `Iterator for &mut I`, whose items
// hold what the boxed iterator does and not the borrow of it; and a `Box<[T; N]>`'s clone and into_iter
use std::collections::BTreeMap;

struct Lines<'a> {
    rest: Box<dyn Iterator<Item = &'a str> + 'a>,
}

impl<'a> Lines<'a> {
    fn next_two(&mut self) -> Vec<&'a str> {
        self.rest.by_ref().take(2).collect()
    }
    fn after(&mut self, n: usize) -> Option<&'a str> {
        (&mut self.rest).skip(n).next()
    }
    fn until(&mut self, end: &str) -> Vec<&'a str> {
        let mut out = vec![];
        for l in self.rest.by_ref() {
            if l == end {
                break;
            }
            out.push(l);
        }
        out
    }
}

fn numbers() -> Box<dyn Iterator<Item = u8>> {
    Box::new(1..20u8)
}

fn few(it: &mut Box<dyn Iterator<Item = u8>>) -> Vec<u8> {
    it.take(2).collect()
}

fn halves<'a>(it: &'a mut Box<dyn Iterator<Item = u8>>) -> impl Iterator<Item = u8> + 'a {
    it.filter(|x| x % 2 == 0).map(|x| x / 2)
}

fn total<I: Iterator<Item = u8>>(mut it: I) -> u32 {
    let first: u32 = it.by_ref().take(3).map(u32::from).sum();
    first * 100 + it.count() as u32
}

fn main() {
    let mut b = numbers();
    println!("{:?} {:?}", few(&mut b), few(&mut b));
    println!("{:?} {:?}", halves(&mut b).take(2).collect::<Vec<_>>(), b.next());
    println!("{:?}", b.by_ref().map(|x| x + 1).take(2).collect::<Vec<_>>());
    println!("{:?}", (&mut b).zip("ab".chars()).collect::<Vec<_>>());
    println!("{:?}", (&mut b).enumerate().nth(1));
    let mut v = vec![];
    v.extend(b.by_ref().take(1));
    v.extend((&mut b).take_while(|x| *x < 17));
    println!("{:?} {:?}", v, b.next());
    println!("{} {:?}", total(&mut b), b.next());

    let text = String::from("a b c d e f g h");
    let mut lines = Lines { rest: Box::new(text.split(' ')) };
    let (two, one) = (lines.next_two(), lines.after(1));
    println!("{:?} {:?} {:?} {:?}", two, one, lines.until("g"), lines.rest.next());

    let mut words: Box<dyn Iterator<Item = &str>> = Box::new(text.split(' '));
    let first = words.by_ref().next();
    let found = words.by_ref().find(|w| *w == "c");
    let mut seen = vec![];
    for w in words.by_ref().take(2) {
        seen.push(w);
    }
    let last = words.by_ref().last();
    println!("{:?} {:?} {:?} {:?} {:?}", first, found, seen, last, words.next());

    let mut many: Vec<Box<dyn Iterator<Item = u8>>> = vec![numbers(), Box::new(vec![7, 8, 9].into_iter())];
    let firsts: Vec<u8> = many.iter_mut().flat_map(|it| it.take(1)).collect();
    println!("{:?} {:?}", firsts, many[1].by_ref().map(|x| x as u32).sum::<u32>());
    let mut maybe = Some(numbers());
    if let Some(it) = &mut maybe {
        println!("{}", it.skip(3).step_by(4).count());
    }
    let mut pairs: Box<dyn Iterator<Item = (u8, String)> + Send> = Box::new((1..5u8).map(|x| (x, x.to_string())));
    let map: BTreeMap<_, _> = pairs.by_ref().take(2).collect();
    println!("{:?} {:?}", map, pairs.next());
    let mut back: Box<dyn DoubleEndedIterator<Item = u8>> = Box::new(1..9u8);
    println!("{:?} {:?} {:?}", back.by_ref().rev().take(2).collect::<Vec<_>>(), back.next_back(), back.next());

    let mut range = 1..9u8;
    let r = &mut range;
    println!("{} {}", r.take(2).count(), r.map(|x| x + 1).take(2).sum::<u8>());
    println!("{:?}", range);

    let array = Box::new([1u8, 2, 3]);
    println!("{}", array.clone().into_iter().map(|x| x + 0).sum::<u8>());
    let names = Box::new([String::from("x"), String::from("y")]);
    for n in names.clone().into_iter().rev() {
        println!("{}", n + "!");
    }
    println!("{:?} {:?}", names.into_iter().map(|n| n.len()).max(), array.into_iter().len());
}
