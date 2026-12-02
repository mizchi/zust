struct Item(u32);

impl Clone for Item {
    fn clone(&self) -> Self {
        Self(self.0 + 1)
    }
}

fn clone_iter<I: Iterator + Clone>(items: I) -> I {
    items.clone()
}

fn main() {
    let item = Item(7);
    let mut refs = clone_iter(vec![&item].into_iter());
    let next = refs.next().unwrap();
    println!("{} {}", next.0, std::ptr::eq(next, &item));

    let mut vals = clone_iter(vec![Item(7)].into_iter());
    println!("{}", vals.next().unwrap().0);
}
