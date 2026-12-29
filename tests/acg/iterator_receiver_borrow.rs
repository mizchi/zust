#[derive(Clone, Copy)]
struct Piece<'a> {
    text: &'a str,
}
impl<'a> Piece<'a> {
    fn parts<'b>(&'b self) -> impl Iterator<Item = Piece<'a>> + 'b {
        std::iter::once(Piece { text: self.text })
    }
}
fn split<'a, I: IntoIterator<Item = Piece<'a>>>(pieces: I) -> Vec<Piece<'a>> {
    let mut out = Vec::new();
    for piece in pieces {
        if piece.text.len() > 1 {
            out.extend(piece.parts());
        } else {
            out.push(piece);
        }
    }
    out
}
fn main() {
    let v = split(vec![Piece { text: "ab" }, Piece { text: "z" }]);
    println!("{} {}", v[0].text, v[1].text);
}
