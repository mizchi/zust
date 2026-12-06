trait Wire {}
impl Wire for [u8] {}

trait Encoder<T: Wire + ?Sized> {
    fn measure(&self) -> usize;
}

impl<T: Wire + ?Sized> Encoder<T> for T {
    fn measure(&self) -> usize { 0 }
}

struct Blank(usize);
impl Encoder<[u8]> for Blank {
    fn measure(&self) -> usize { self.0 }
}

fn inline<T: Wire + ?Sized, A: Encoder<T>>(items: &[A]) -> usize {
    items[0].measure()
}

fn by_predicate<T: Wire + ?Sized>(item: &Blank) -> usize
where
    Blank: Encoder<T>,
{
    item.measure()
}

fn sizes<const N: usize>(lengths: [usize; N]) -> usize {
    let encoded = lengths.map(Blank);
    inline::<_, _>(&encoded)
}

fn main() {
    println!("{} {}", sizes([31]), by_predicate::<_>(&Blank(33)));
}
