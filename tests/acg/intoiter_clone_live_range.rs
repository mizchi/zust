// seq-macro peeks through a mutable reference after moving tokens out of the iterator.
// Check which elements actually get cloned, including when the live range is empty.
struct Token(u32);

impl Clone for Token {
    fn clone(&self) -> Self {
        println!("clone {}", self.0);
        Token(self.0)
    }
}

fn peek(it: &mut std::vec::IntoIter<Token>) {
    let mut copy = it.clone();
    println!("length {}", copy.len());
    if let Some(token) = copy.next() {
        println!("first {}", token.0);
    }
}

fn main() {
    let mut it = vec![Token(1), Token(2), Token(3), Token(4)].into_iter();
    it.next();
    it.next_back();
    peek(&mut it);
    it.next();
    peek(&mut it);
    it.next();
    peek(&mut it);
}
