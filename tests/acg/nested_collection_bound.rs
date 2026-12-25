use std::collections::{HashMap, HashSet};

trait Gather: Iterator + Sized {
    fn gather<C: FromIterator<Self::Item>>(self) -> C {
        self.collect()
    }
}
impl<I: Iterator> Gather for I {}

fn main() {
    let mut indexes = HashMap::new();
    indexes.insert("a", 3usize);
    indexes.insert("b", 4usize);
    let mut deps = HashMap::<_, HashSet<_>>::new();
    deps.entry("a").or_default().insert("b");
    let mapped = deps
        .into_iter()
        .map(|(key, values)| {
            (
                indexes[key],
                values
                    .into_iter()
                    .map(|v| indexes[v])
                    .gather::<HashSet<_>>(),
            )
        })
        .gather::<HashMap<_, _>>();
    println!("{:?}", mapped);
}
