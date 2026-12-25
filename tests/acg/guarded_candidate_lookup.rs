fn lookup<'a>(values: &[&'a str], prefix: &str) -> Option<&'a str> {
    let candidates: Vec<(usize, &'a str)> =
        values.iter().enumerate().map(|(i, s)| (i, *s)).collect();
    let find = |p: &str| {
        candidates
            .iter()
            .map(|(i, s)| (values[*i].len(), *s))
            .filter(|(_, s)| s.starts_with(p))
            .min_by_key(|(len, _)| *len)
            .map(|x| x.1)
    };
    let selected = find(prefix)?;
    drop(candidates);
    Some(selected)
}

fn classify(pair: (u8, u8, u8)) -> Vec<u16> {
    match pair {
        (0, a, b) | (1, b, a) if a < b => {
            let mut out = vec![];
            out.push(u16::from(a));
            out.push(u16::from(b));
            out
        }
        _ => {
            let mut out = vec![];
            out.push(0);
            out
        }
    }
}
fn main() {
    let words = ["alpha", "abc", "xyz"];
    println!("{:?} {:?}", lookup(&words, "a"), lookup(&words, "q"));
    println!(
        "{:?} {:?} {:?}",
        classify((0, 1, 3)),
        classify((1, 3, 2)),
        classify((1, 2, 4))
    );
}
