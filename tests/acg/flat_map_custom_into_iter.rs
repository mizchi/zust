struct Fields(Vec<u32>);

impl IntoIterator for Fields {
    type Item = u32;
    type IntoIter = std::vec::IntoIter<u32>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a> IntoIterator for &'a Fields {
    type Item = &'a u32;
    type IntoIter = std::slice::Iter<'a, u32>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

fn pass_through(fields: Fields) -> Fields {
    fields
}

fn typed_flat_map(
    it: std::vec::IntoIter<Fields>,
) -> std::iter::FlatMap<std::vec::IntoIter<Fields>, Fields, fn(Fields) -> Fields> {
    it.flat_map(pass_through as fn(Fields) -> Fields)
}

fn nested_map<I: IntoIterator<Item = (u32, Vec<u32>)>>(source: I) -> Vec<u32> {
    source.into_iter().flat_map(|(offset, fields)| {
        fields.into_iter().enumerate().map(move |(index, value)| {
            offset + index as u32 + value
        })
    }).collect()
}

fn main() {
    let inputs = vec![(39, vec![1, 2]), (0, vec![])];
    assert_eq!(nested_map(inputs), vec![40, 42]);
    let mut owned = typed_flat_map(vec![Fields(vec![7, 8])].into_iter());
    assert_eq!(owned.next(), Some(7));
    assert_eq!(owned.next(), Some(8));
    assert_eq!(owned.next(), None);
    let entries = [Fields(vec![40]), Fields(vec![]), Fields(vec![2])];
    let mut calls = 0;
    let mut iter = entries.iter().flat_map(|fields| {
        calls += 1;
        fields
    });
    assert_eq!(iter.next(), Some(&40));
    assert_eq!(iter.next(), Some(&2));
    assert_eq!(iter.next(), None);
    drop(iter);
    println!("{calls} {}", entries[0].0[0]);
}
