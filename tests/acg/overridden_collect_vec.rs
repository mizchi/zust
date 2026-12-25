struct Pairs<'a>(&'a [(u32, u32)]);

impl<'a> Iterator for Pairs<'a> {
    type Item = (&'a u32, &'a u32);

    fn next(&mut self) -> Option<Self::Item> {
        let (pair, tail) = self.0.split_first()?;
        self.0 = tail;
        Some((&pair.0, &pair.1))
    }

    fn collect<C: FromIterator<Self::Item>>(self) -> C {
        self.0.iter().map(|p| (&p.0, &p.1)).collect()
    }
}

fn main() {
    let input = [(1, 4), (2, 3)];
    let mut entries = Pairs(&input).collect::<Vec<_>>();
    entries.sort_by_key(|(_, n)| **n);
    for (a, b) in entries {
        println!("{a} {b}");
    }
}
