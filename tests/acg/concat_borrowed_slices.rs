fn concat_words(left: &[String], right: &[String]) -> Vec<String> {
    [left, &[], right].concat()
}

fn main() {
    let data: &[u8] = &[0, 128, 255];
    let pieces: &[&[u8]] = &[&data[..1], &[], &data[1..]];
    let joined = pieces.concat();
    println!("{:?} {:?}", joined, Vec::<&[u8]>::new().concat());

    let left = [String::from("alpha")];
    let right = [String::from("beta")];
    let mut words = concat_words(&left, &right);
    words[0].push('!');
    println!("{} {} {}", left[0], words[0], words[1]);
}
