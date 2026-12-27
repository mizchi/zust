#[derive(Clone, Copy)]
struct Builder(u32);
struct Node<'a>(&'a u32);
impl Builder {
    fn pack<'a>(self, child: Option<Node<'a>>) -> u32 {
        self.0 + *child.unwrap().0
    }
}
struct Parser<'a> {
    data: &'a u32,
    idx: u32,
    ast: Builder,
}
impl<'a> Parser<'a> {
    fn eat(&mut self) -> bool {
        self.idx += 1;
        true
    }
    fn part(&mut self, _k: i32) -> Node<'a> {
        self.idx += 1;
        Node(self.data)
    }
    fn parse(&mut self) -> u32 {
        let alternate = self.eat().then(|| self.part(1));
        self.ast.pack(alternate)
    }
}
fn main() {
    let mut p = Parser {
        data: &42,
        idx: 0,
        ast: Builder(1),
    };
    println!("{}", p.parse());
}
