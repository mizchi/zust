fn main() {
    let mut words = vec!["alpha".to_string(), "beta".to_string()].into_iter();
    let mut buffered = Vec::new();
    buffered.extend(words.by_ref());
    println!("{:?} {:?}", buffered, words.next());
    let mut mapped = (1..=3).map(|x| x + 1);
    let mut numbers: Vec<i32> = vec![];
    numbers.extend(&mut mapped);
    println!("{:?} {:?}", numbers, mapped.next());
    let mut it = [7, 8, 9].iter().copied();
    numbers.extend(it.by_ref().take(1));
    println!("{:?} {:?}", numbers, it.next());
}
