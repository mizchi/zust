fn length<I: ExactSizeIterator>(iter: &I) -> usize {
    iter.len()
}

fn main() {
    let data = [10, 20, 30];
    let mut shorter = data.iter().take(2);
    let mut longer = data.iter().take(7);
    println!("{} {}", length(&shorter), length(&longer));
    println!("{:?} {:?}", shorter.next(), longer.next());
    println!("{} {}", shorter.len(), longer.len());
    println!("{}", data.iter().take(0).len());
}
