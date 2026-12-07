fn last_label(domain: &[char]) -> &[char] {
    domain.rsplit(|character| *character == '.').next().unwrap()
}

fn main() {
    let labels = ['.', 'a', '.', 'b', '.'];
    let mut pieces = labels.rsplit(|character| *character == '.');
    println!("{:?} {:?}", pieces.next(), pieces.next_back());
    println!("{:?} {:?}", pieces.next(), pieces.next_back());
    println!("{:?} {:?}", pieces.next(), pieces.next_back());

    let domain = ['a', '.', 'j', 'p'];
    println!("{:?} {:?}", last_label(&domain), "a.jp".rsplit('.').next());
}
