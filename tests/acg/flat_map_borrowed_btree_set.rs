use std::collections::BTreeSet;

fn main() {
    let empty = BTreeSet::new();
    let mut names = BTreeSet::new();
    names.insert(String::from("second"));
    names.insert(String::from("first"));
    let mut others = BTreeSet::new();
    others.insert(String::from("third"));

    let sets = [&empty, &names, &others];
    let joined = sets.into_iter().flat_map(|set| set).collect::<Vec<_>>();
    println!("{} {} {} {}", joined[0], joined[1], joined[2], names.len());
    println!("{}", sets.into_iter().flatten().count());
}
