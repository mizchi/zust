fn main() {
    let s = "héllo";
    println!("{:?}", s.chars().nth_back(1));
    println!("{:?}", s.char_indices().nth_back(1));

    let mut it = "aé🍣".char_indices();
    println!("{:?} {:?} {:?}", it.nth_back(1), it.next(), it.nth_back(8));
}
