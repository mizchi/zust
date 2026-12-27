// `own<'x>(h: &'x H<'_>) -> Option<&'x str>`: the result keeps the borrow of the reference passed.
#[derive(Clone, Debug)]
struct H<'a> {
    buf: &'a str,
    own: String,
}
struct Inc<'a> {
    h: H<'a>,
    n: u8,
}
impl<'a> Inc<'a> {
    fn header(&self) -> &H<'a> {
        &self.h
    }
    fn add(&mut self, n: u8) {
        self.n += n;
    }
}
fn own<'x>(h: &'x H<'_>) -> Option<&'x str> {
    Some(&h.own)
}
fn main() {
    let d = String::from("abc");
    let mut i = Inc {
        h: H {
            buf: &d[..],
            own: "k".into(),
        },
        n: 0,
    };
    let g = own(i.header());
    i.add(4);
    println!("{g:?} {}", i.n);
}
