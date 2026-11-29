// `[a, b].into_iter()` / `a.into_iter()` of values that need drop, outside a `for` loop: `v.extend([..])`, a generic
// fn's `I: IntoIterator` given an array, a kept `let it = a.into_iter();`. The elements move into a Vec, whose
// into_iter yields them by value, as edition 2021's array IntoIter
fn total<I: IntoIterator<Item = String>>(xs: I) -> usize {
    xs.into_iter().map(|s| s.len()).sum()
}
fn main() {
    let a = [String::from("ab"), String::from("cde")];
    let mut v = vec![String::from("z")];
    v.extend([String::from("x"), String::from("y")]);
    println!("{:?}", v);
    let it = a.into_iter();
    let joined: Vec<String> = it.map(|s| s + "!").collect();
    println!("{:?}", joined);
    println!("{}", total([String::from("q"), String::from("rs")]));
    let mut it2 = [String::from("1"), String::from("2"), String::from("3")].into_iter();
    println!("{:?} {:?}", it2.next(), it2.len());
    let w: Vec<(usize, String)> = [String::from("p")].into_iter().enumerate().collect();
    println!("{:?}", w);
}
