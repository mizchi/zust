// `collect()` into a type of the program's that implements FromIterator (proc-macro2's TokenStream): the call is that
// impl's `from_iter`, of the iterator's Item where there are several (`FromIterator<TokenTree>` /
// `FromIterator<TokenStream>`), whether the type comes from a turbofish, an annotation, the function's result or a
// parameter; and of a generic one, `impl<T> FromIterator<T> for MyVec<T>`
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
}
