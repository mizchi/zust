// `.into()` of a type with the program's own `impl Into<&str> for UniCase<&str>` where the type itself is expected
// (unicase's, mime_guess's `(*k).into()` of `K: Copy + Into<UniCase<&'static str>>` with K = UniCase<&str>): std's
// `impl<T> From<T> for T`, the value itself, which the target picks ("mismatched types: expected `UniCase<&str>`,
// found `&str`" before). Where a `&str` is expected it is the program's impl
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UniCase<S>(S);

impl<S: AsRef<str>> UniCase<S> {
    pub fn new(s: S) -> Self {
        UniCase(s)
    }
}

impl<S: AsRef<str>> From<S> for UniCase<S> {
    fn from(s: S) -> Self {
        UniCase::new(s)
    }
}

impl<'a> Into<&'a str> for UniCase<&'a str> {
    fn into(self) -> &'a str {
        self.0
    }
}

static MIME: &[(UniCase<&'static str>, u8)] = &[(UniCase("a"), 1), (UniCase("b"), 2)];
static REV: &[(&'static str, u8)] = &[("x", 3), ("y", 4)];

fn map_lookup<K, V>(map: &'static [(K, V)], key: &str) -> Option<V>
where
    K: Copy + Into<UniCase<&'static str>>,
    V: Copy,
{
    map.binary_search_by_key(&UniCase::new(key), |(k, _)| (*k).into()).ok().map(|i| map[i].1)
}

fn same(k: UniCase<&'static str>) -> UniCase<&'static str> {
    k.into()
}

fn main() {
    let s: &str = UniCase("q").into();
    println!("{:?} {:?} {:?} {:?} {}", map_lookup(MIME, "b"), map_lookup(REV, "x"), map_lookup(REV, "z"), same(UniCase("c")), s);
}
