// A closure's parameter pattern `&mut (ref k, ref mut v)` (hashbrown's ExtractIf::next): the bindings borrow the
// two fields of what the reference points to, not all of it, so the shared borrow of one and the mutable borrow of
// the other do not conflict.
struct Raw<T> {
    v: Vec<T>,
}

impl<T> Raw<T> {
    fn next(&mut self, mut f: impl FnMut(&mut T) -> bool) -> Option<T> {
        let mut i = 0;
        while i < self.v.len() {
            if f(&mut self.v[i]) {
                return Some(self.v.remove(i));
            }
            i += 1;
        }
        None
    }
}

struct ExtractIf<K, V, F> {
    f: F,
    inner: Raw<(K, V)>,
}

impl<K, V, F> Iterator for ExtractIf<K, V, F>
where
    F: FnMut(&K, &mut V) -> bool,
{
    type Item = (K, V);
    fn next(&mut self) -> Option<Self::Item> {
        let f = &mut self.f;
        self.inner.next(|&mut (ref k, ref mut v)| f(k, v))
    }
}

fn call(mut f: impl FnMut(&mut (u8, u8)) -> bool) -> bool {
    let mut t = (1u8, 2u8);
    let r = f(&mut t);
    println!("{:?}", t);
    r
}

fn main() {
    let e = ExtractIf {
        f: |k: &u8, v: &mut u8| {
            *v += 1;
            *k % 2 == 0
        },
        inner: Raw { v: vec![(1u8, 1u8), (2, 2), (4, 4)] },
    };
    let out: Vec<(u8, u8)> = e.collect();
    println!("{:?}", out);
    println!("{}", call(|&mut (ref k, ref mut v)| {
        *v += *k;
        true
    }));
    let mut p = (String::from("a"), 1u8);
    match &mut p {
        &mut (ref s, ref mut n) => *n += s.len() as u8,
    }
    println!("{:?}", p);
}
