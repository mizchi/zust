use std::vec;

fn replace<I: IntoIterator<Item = u8>>(
    xs: &mut Vec<u8>,
    it: I,
) -> vec::Splice<'_, <I as IntoIterator>::IntoIter> {
    xs.splice(1..3, it)
}

fn prefix(xs: &mut Vec<u8>) -> std::vec::Splice<'_, std::vec::IntoIter<u8>> {
    xs.splice(..1, vec![4u8, 5])
}
fn main() {
    let mut xs = vec![1u8, 2, 3, 4];
    let removed = replace(&mut xs, vec![8u8, 9, 10]).collect::<Vec<_>>();
    println!("{:?} {:?}", removed, xs);
    let mut more = replace(&mut xs, [11u8, 12]);
    println!("{:?}", more.next());
    drop(more);
    println!("{:?}", xs);
    println!("{:?}", prefix(&mut xs).collect::<Vec<_>>());
    println!("{:?}", xs);
}
