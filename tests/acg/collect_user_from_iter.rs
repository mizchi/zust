// `collect()` into a type of the program's that implements FromIterator (proc-macro2's TokenStream): the call is that
// impl's `from_iter`, of the iterator's Item where there are several (`FromIterator<TokenTree>` /
// `FromIterator<TokenStream>`), whether the type comes from a turbofish, an annotation, the function's result or a
// parameter; and of a generic one, `impl<T> FromIterator<T> for MyVec<T>`. Not an inherent `from_iter` of the type, nor
// another instance's impl (`Bucket<u8>` / `Bucket<u16>`); and an iterator's own `collect` is that one
#[derive(Debug, Clone)]
enum TokenTree {
    Ident(String),
    Punct(char),
}

#[derive(Debug, Default)]
struct TokenStream {
    inner: Vec<TokenTree>,
}

impl FromIterator<TokenTree> for TokenStream {
    fn from_iter<I: IntoIterator<Item = TokenTree>>(trees: I) -> Self {
        TokenStream { inner: trees.into_iter().collect() }
    }
}

impl FromIterator<TokenStream> for TokenStream {
    fn from_iter<I: IntoIterator<Item = TokenStream>>(streams: I) -> Self {
        let mut v = Vec::new();
        for s in streams {
            v.extend(s.inner);
        }
        TokenStream { inner: v }
    }
}

struct Sum(u32);

impl FromIterator<u8> for Sum {
    fn from_iter<I: IntoIterator<Item = u8>>(it: I) -> Self {
        Sum(it.into_iter().map(|b| b as u32).sum())
    }
}

#[derive(Debug)]
struct MyVec<T> {
    items: Vec<T>,
}

impl<T> FromIterator<T> for MyVec<T> {
    fn from_iter<I: IntoIterator<Item = T>>(it: I) -> Self {
        let mut items = Vec::new();
        for x in it {
            items.push(x);
        }
        MyVec { items }
    }
}

struct Words(Vec<String>);

impl<'a> FromIterator<&'a str> for Words {
    fn from_iter<I: IntoIterator<Item = &'a str>>(it: I) -> Self {
        Words(it.into_iter().map(|s| s.to_uppercase()).collect())
    }
}

fn words(s: &str) -> Words {
    s.split(' ').collect()
}

fn count(v: MyVec<u32>) -> usize {
    v.items.len()
}

// (an inherent from_iter beside the impl: collect is the impl's)
struct Odd(u32);

impl Odd {
    #[allow(dead_code)]
    fn from_iter<I>(_: I) -> Self {
        Odd(99)
    }
}

impl FromIterator<u8> for Odd {
    fn from_iter<I: IntoIterator<Item = u8>>(it: I) -> Self {
        Odd(it.into_iter().map(|b| b as u32).sum())
    }
}

// (an iterator with its own collect: that one)
struct Three(u8);

impl Iterator for Three {
    type Item = u8;
    fn next(&mut self) -> Option<u8> {
        if self.0 < 3 {
            self.0 += 1;
            Some(self.0)
        } else {
            None
        }
    }
}

impl Three {
    fn collect(self) -> Sum {
        Sum(77)
    }
}

// (impls for two instances of one type)
struct Bucket<T>(Vec<T>, u32);

impl FromIterator<u8> for Bucket<u8> {
    fn from_iter<I: IntoIterator<Item = u8>>(it: I) -> Self {
        Bucket(it.into_iter().collect(), 8)
    }
}

impl FromIterator<u16> for Bucket<u16> {
    fn from_iter<I: IntoIterator<Item = u16>>(it: I) -> Self {
        Bucket(it.into_iter().collect(), 16)
    }
}

fn main() {
    let a: TokenStream = vec![TokenTree::Ident("x".into()), TokenTree::Punct('+')].into_iter().collect();
    let b: TokenStream = vec![TokenStream { inner: a.inner.clone() }, TokenStream::default()].into_iter().collect();
    let c = "ab".chars().map(TokenTree::Punct).collect::<TokenStream>();
    let s: Sum = [1u8, 2, 3].iter().copied().collect();
    println!("{} {} {:?} {}", a.inner.len(), b.inner.len(), c.inner, s.0);
    let a: MyVec<u8> = (1..4u8).collect();
    let b = vec!["x", "y"].into_iter().collect::<MyVec<&str>>();
    let n = count((0..5u32).filter(|x| x % 2 == 0).collect());
    let w = words("hi there");
    println!("{:?} {:?} {} {:?}", a.items, b.items, n, w.0);
    let o: Odd = vec![1u8, 2, 3].into_iter().collect();
    let t: Sum = Three(0).collect();
    let b8: Bucket<u8> = vec![1u8, 2].into_iter().collect();
    let b16: Bucket<u16> = vec![1u16, 2, 3].into_iter().collect();
    println!("{} {} {} {} {} {}", o.0, t.0, b8.0.len(), b8.1, b16.0.len(), b16.1);
}
