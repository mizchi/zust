fn keep_slot<'a, 'b>(item: &'a &'b u8, _: u8) -> &'a &'b u8 {
    item
}

fn main() {
    let input = 7;
    let refs = vec![&input];
    let weights = vec![1];
    let slots: Vec<_> = refs.iter().zip(weights.iter().copied())
        .map(|(item, weight)| keep_slot(item, weight))
        .collect();
    drop(refs);
    println!("{}", slots[0]);
}
