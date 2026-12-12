// Two type parameters bounded by one trait with different arguments, both given one type whose impl leaves the
// trait's argument open (`impl<T: Copy> Static<Option<T>> for On`): each receiver's method by its own parameter's
// bound (data-encoding's `encode_wrap_len`).
trait Static<T: Copy>: Copy {
    fn val(self) -> T;
}
#[derive(Copy, Clone)]
struct N3;
impl Static<usize> for N3 { fn val(self) -> usize { 3 } }
#[derive(Copy, Clone)]
struct On;
impl<T: Copy> Static<Option<T>> for On {
    fn val(self) -> Option<T> { None }
}
#[derive(Copy, Clone)]
struct Os<T>(T);
impl<T: Copy> Static<Option<T>> for Os<T> {
    fn val(self) -> Option<T> { Some(self.0) }
}
fn pad_len<B: Static<usize>, P: Static<Option<u8>>>(bit: B, pad: P, len: usize) -> usize {
    match pad.val() {
        None => len * bit.val(),
        Some(_) => len + bit.val(),
    }
}
fn wrap_len<'a, B: Static<usize>, P: Static<Option<u8>>, W: Static<Option<(usize, &'a [u8])>>>(bit: B, pad: P, wrap: W, ilen: usize) -> usize {
    let olen = pad_len(bit, pad, ilen);
    match wrap.val() {
        None => olen,
        Some((col, end)) => olen + end.len() * col,
    }
}
// (the methods by their paths)
fn by_path<P: Static<Option<u8>>, W: Static<Option<(usize, u8)>>>(pad: P, wrap: W) -> usize {
    let a = match Static::val(pad) {
        None => 1,
        Some(x) => x as usize,
    };
    let b = match <W as Static<Option<(usize, u8)>>>::val(wrap) {
        None => 10,
        Some((c, e)) => c + e as usize,
    };
    a + b
}
fn both<P: Static<Option<u8>>, W: Static<Option<(usize, u8)>>>(pad: P, wrap: W) -> (Option<u8>, Option<(usize, u8)>) {
    let p = &pad;
    (p.val(), (&wrap).val())
}
trait Pick<T> {
    fn make<U>(other: &U) -> Self;
}
struct Picked(usize);
impl<T> Pick<T> for Picked {
    fn make<U>(_: &U) -> Self { Self(std::mem::size_of::<T>()) }
}
fn by_owner<P: Pick<u8>, W: Pick<u16>>(p: &P) -> W {
    W::make(p)
}
fn by_qualified_owner<P: Pick<u8>, W: Pick<u16>>(p: &P) -> W {
    <W as Pick<u16>>::make(p)
}

trait Parser<I> {
    fn accepts(&mut self, input: I) -> bool;

    fn input_width(&mut self) -> usize {
        core::mem::size_of::<I>()
    }

    fn parse(&mut self, input: I) -> usize {
        let width = self.input_width();
        if self.accepts(input) { width } else { 0 }
    }
}

impl<F, I> Parser<I> for F
where
    F: FnMut(I) -> bool,
{
    fn accepts(&mut self, input: I) -> bool {
        self(input)
    }
}

fn main() {
    let p = Picked(0);
    assert_eq!(by_owner::<Picked, Picked>(&p).0, 2);
    assert_eq!(by_qualified_owner::<Picked, Picked>(&p).0, 2);
    let e: &[u8] = b"\r\n";
    println!("{} {}", wrap_len(N3, On, On, 10), wrap_len(N3, Os(1u8), Os((3usize, e)), 10));
    println!("{} {}", wrap_len(N3, On, Os((2usize, e)), 10), wrap_len(N3, Os(1u8), On, 10));
    println!("{} {} {}", by_path(On, On), by_path(Os(4u8), On), by_path(On, Os((5usize, 6u8))));
    println!("{:?} {:?}", both(On, On), both(Os(1u8), Os((2usize, 3u8))));
    let mut parser = |input: u16| input == 15;
    println!("{}", <_ as Parser<u16>>::parse(&mut parser, 15u16));
}
