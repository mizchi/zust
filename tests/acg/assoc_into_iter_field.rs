// A struct's field of type `<Vec<T> as IntoIterator>::IntoIter` / `<&[T] as IntoIterator>::IntoIter` (serde's
// SeqDeserializer), laid out before any method is read
enum Content<'de> {
    U8(u8),
    S(&'de str),
}

struct SeqDeserializer<'de> {
    iter: <Vec<Content<'de>> as IntoIterator>::IntoIter,
    count: usize,
}

struct SeqRefDeserializer<'a> {
    iter: <&'a [u8] as IntoIterator>::IntoIter,
    sum: u32,
}

fn main() {
    let mut s = SeqDeserializer { iter: vec![Content::U8(3), Content::S("x")].into_iter(), count: 0 };
    while let Some(c) = s.iter.next() {
        s.count += 1;
        match c {
            Content::U8(n) => println!("{n}"),
            Content::S(t) => println!("{t}"),
        }
    }
    println!("{}", s.count);
    let v = vec![4u8, 5, 6];
    let mut r = SeqRefDeserializer { iter: v[..].into_iter(), sum: 0 };
    while let Some(x) = r.iter.next() {
        r.sum += *x as u32;
    }
    println!("{}", r.sum);
}
