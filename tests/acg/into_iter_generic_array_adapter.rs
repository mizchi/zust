// `groups.into_iter().enumerate()` with `G: IntoIterator` given arrays, a Vec and nested maps (regex-automata's GroupInfo::new)
fn new<P, G, N>(pattern_groups: P) -> usize
where
    P: IntoIterator<Item = G>,
    G: IntoIterator<Item = Option<N>>,
    N: AsRef<str>,
{
    let mut total = 0;
    for (pi, groups) in pattern_groups.into_iter().enumerate() {
        let mut groups_iter = groups.into_iter().enumerate();
        match groups_iter.next() {
            None => return 1000,
            Some((_, Some(_))) => return 2000,
            Some((_, None)) => {}
        }
        for (gi, name) in groups_iter {
            total += pi * 10 + gi + name.map_or(0, |n| n.as_ref().len());
        }
    }
    total
}
fn main() {
    let a = new([[None::<&str>]]);
    let b = new([[None, Some("ab")], [None, Some("c")]]);
    let c = new(core::iter::empty::<[Option<&str>; 0]>());
    let v: Vec<Vec<Option<String>>> = vec![vec![None, Some("xyz".to_string())]];
    let d = new(v.iter().map(|x| x.iter().map(|y| y.as_ref())));
    println!("{} {} {} {}", a, b, c, d);
}
