trait Size {
    fn size(&self) -> usize;
}

impl Size for str {
    fn size(&self) -> usize {
        self.len()
    }
}

fn size(s: &String) -> usize {
    (**s).size()
}

fn main() {
    let mut s = String::from("abcé");
    println!("{} {}", size(&s), (*s).len());
    (*s).make_ascii_uppercase();
    println!("{}", s);
}
