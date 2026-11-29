// `.flatten()` of an iterator of values of the program's types that are IntoIterator (not iterators themselves):
// through their into_iter, as std's Flatten (proc-macro2's `streams.into_iter().flatten()` of its TokenStreams)
struct Bag(Vec<u8>);

impl IntoIterator for Bag {
    type Item = u8;
    type IntoIter = std::vec::IntoIter<u8>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

#[derive(Clone)]
struct Words(String);

impl IntoIterator for Words {
    type Item = String;
    type IntoIter = std::vec::IntoIter<String>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.split(' ').map(|w| w.to_string()).collect::<Vec<_>>().into_iter()
    }
}

fn total<I: IntoIterator<Item = Bag>>(bags: I) -> u32 {
    bags.into_iter().flatten().map(|b| b as u32).sum()
}

fn main() {
    let flat: Vec<u8> = vec![Bag(vec![9]), Bag(vec![]), Bag(vec![10, 11])].into_iter().flatten().collect();
    println!("{:?}", flat);
    let ws: Vec<String> = vec![Words("a b".into()), Words("c".into())].into_iter().flatten().collect();
    println!("{:?}", ws);
    println!("{}", total(vec![Bag(vec![1, 2]), Bag(vec![3])]));
    println!("{}", total(std::iter::once(Bag(vec![40, 2]))));
    let nested: Vec<i32> = vec![vec![1], vec![2, 3]].into_iter().flatten().collect();
    let opts: Vec<i32> = vec![Some(1), None, Some(3)].into_iter().flatten().collect();
    println!("{:?} {:?}", nested, opts);
}
