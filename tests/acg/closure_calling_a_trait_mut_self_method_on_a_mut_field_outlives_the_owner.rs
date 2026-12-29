// A closure that calls a trait's `&mut self` method on a field that is a `&mut` (of the impl's type, or of a trait
// object) captures a unique borrow of what it points to, not the field: it can outlive the function that owns the
// struct, as a returned iterator or `impl FnMut`.
trait Decode {
    fn value(&mut self, entry: &u32) -> u32;
}

struct Reader(u32);

impl Decode for Reader {
    fn value(&mut self, entry: &u32) -> u32 {
        self.0 += 1;
        self.0 * 100 + *entry
    }
}

struct Tags<'lt, R: Decode + ?Sized> {
    decoder: &'lt mut R,
    entries: &'lt Vec<u32>,
}

struct Directory<'lt> {
    inner: Tags<'lt, dyn Decode + 'lt>,
}

impl<'l> Directory<'l> {
    fn values(self) -> impl Iterator<Item = u32> + 'l {
        self.inner.entries.iter().map(|entry| self.inner.decoder.value(entry))
    }
}

struct Holder<'a> {
    reader: &'a mut Reader,
}

fn counter<'a>(holder: Holder<'a>) -> impl FnMut(&u32) -> u32 + 'a {
    |entry| holder.reader.value(entry)
}

fn main() {
    let mut reader = Reader(0);
    let entries = vec![1, 2, 3];
    let directory = Directory { inner: Tags { decoder: &mut reader, entries: &entries } };
    println!("{:?}", directory.values().collect::<Vec<_>>());
    {
        let mut count = counter(Holder { reader: &mut reader });
        println!("{} {}", count(&7), count(&8));
    }
    println!("{}", reader.0);
}
