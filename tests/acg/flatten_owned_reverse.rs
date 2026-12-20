struct Row(Vec<u32>);
impl IntoIterator for Row {
    type Item = u32;
    type IntoIter = std::vec::IntoIter<u32>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}
fn main() {
    let a = Some(Row(vec![1, 2, 3]));
    println!("{:?}", a.into_iter().flatten().rev().collect::<Vec<_>>());
    let mut i = vec![Row(vec![1, 2]), Row(vec![]), Row(vec![3, 4])]
        .into_iter()
        .flatten();
    println!(
        "{:?} {:?} {:?} {:?} {:?}",
        i.next(),
        i.next_back(),
        i.next_back(),
        i.next_back(),
        i.next()
    );
    println!(
        "{:?}",
        vec![Some(1), None, Some(3)]
            .into_iter()
            .flatten()
            .rev()
            .collect::<Vec<_>>()
    );
    println!(
        "{:?}",
        vec![Ok::<_, ()>(1), Err(()), Ok(3)]
            .into_iter()
            .flatten()
            .rev()
            .collect::<Vec<_>>()
    );
    println!(
        "{:?}",
        vec![vec![1, 2], vec![3, 4]]
            .into_iter()
            .flatten()
            .rev()
            .collect::<Vec<_>>()
    );
}
