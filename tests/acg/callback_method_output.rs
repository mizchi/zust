struct Node<'a>(&'a u32);
struct Parser<'a> {
    input: &'a u32,
    n: u32,
}
impl<'a> Parser<'a> {
    fn part(&mut self) -> Node<'a> {
        Node(self.input)
    }
    fn pos(&self) -> u32 {
        self.n
    }
    fn advance(&mut self) {
        self.n += 1
    }
    fn context<F, T>(&mut self, flag: u32, f: F) -> T
    where
        F: FnOnce(&mut Self) -> T,
    {
        self.n += flag;
        f(self)
    }
    fn parse(&mut self) -> u32 {
        let value = true.then(|| self.context(3, Self::part));
        self.advance();
        self.pos() + *value.unwrap().0
    }
}
fn main() {
    let mut p = Parser { input: &42, n: 0 };
    println!("{}", p.parse())
}
