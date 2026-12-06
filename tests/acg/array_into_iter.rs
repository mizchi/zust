use std::array::IntoIter;

fn values<const N: usize>(xs: [String; N]) -> IntoIter<String, N> {
    xs.into_iter()
}

fn main() {
    let mut iterator = values([String::from("one"), String::from("two"), String::from("three")]);
    println!("{} {} {:?}", iterator.next().unwrap(), iterator.next_back().unwrap(), iterator.as_slice());
    iterator.as_mut_slice()[0].push('!');
    println!("{} {}", iterator.len(), iterator.next().unwrap());
    println!("{} {}", iterator.next().is_none(), iterator.next_back().is_none());
}
