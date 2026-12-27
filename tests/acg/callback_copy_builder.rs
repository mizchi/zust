#[derive(Clone, Copy)]
struct Builder<'a>(&'a u32);
struct Node<'a>(&'a u32);
impl<'a> Builder<'a> {
    fn get(&self) -> Node<'a> {
        Node(self.0)
    }
    fn make<T>(self) -> Node<'a> {
        Node(self.0)
    }
}
struct Parser<'a> {
    ast: Builder<'a>,
    idx: u32,
}
impl<'a> Parser<'a> {
    fn touch(&mut self) {
        self.idx += 1;
    }
    fn missing(&mut self) -> Option<Node<'a>> {
        None
    }
    fn parse(&mut self) -> u32 {
        let child = self.missing().unwrap_or_else(|| self.ast.make::<u8>());
        self.touch();
        let other = self.missing().unwrap_or_else(|| self.ast.get());
        self.touch();
        *child.0 + *other.0 + self.idx
    }
}
fn main() {
    let mut p = Parser {
        ast: Builder(&42),
        idx: 0,
    };
    println!("{}", p.parse());
}
