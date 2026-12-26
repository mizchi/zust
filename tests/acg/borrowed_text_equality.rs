fn main() {
    let names = vec!["alpha", "beta"];
    let owned = vec![String::from("alpha"), String::from("gamma")];
    for name in &names {
        let count = owned.iter().filter(|word| word == name).count();
        let other = owned.iter().filter(|word| name != word).count();
        println!("{} {}", count, other);
    }
    let word = String::from("beta");
    let text = "beta";
    println!("{} {}", &&word == &&text, &&&text == &&&word);

    let mut seen = vec![];
    for name in ["alpha", "beta", "alpha"] {
        if seen.iter().any(|(k, n)| *k == 1 && n == name) {
            continue;
        }
        seen.push((1, name.to_string()));
    }
    println!("{:?}", seen);
}
