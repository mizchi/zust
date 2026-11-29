// Impls of one trait with other arguments for one type, told apart by the argument's Item: `I: IntoIterator<Item = A>`
// of `impl FromIterator<A> for S` / `impl FromIterator<B> for S` (proc-macro2's fallback TokenStream: FromIterator
// and Extend of TokenTree and of TokenStream), and one whose result's type differs by the impl
#[derive(Clone, Debug)]
enum TokenTree {
    Ident(String),
    Punct(char),
}

#[derive(Clone, Debug, Default)]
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

impl Extend<TokenTree> for TokenStream {
    fn extend<I: IntoIterator<Item = TokenTree>>(&mut self, trees: I) {
        for t in trees {
            self.inner.push(t);
        }
    }
}

impl Extend<TokenStream> for TokenStream {
    fn extend<I: IntoIterator<Item = TokenStream>>(&mut self, streams: I) {
        for s in streams {
            self.inner.extend(s.inner);
        }
    }
}

trait Conv<A> {
    type Out;
    fn conv<I: IntoIterator<Item = A>>(it: I) -> Self::Out;
}

struct S;

impl Conv<u8> for S {
    type Out = u32;
    fn conv<I: IntoIterator<Item = u8>>(it: I) -> u32 {
        it.into_iter().map(|b| b as u32).sum()
    }
}

impl Conv<char> for S {
    type Out = String;
    fn conv<I: IntoIterator<Item = char>>(it: I) -> String {
        it.into_iter().collect()
    }
}

fn main() {
    let a = TokenStream::from_iter(vec![TokenTree::Ident("x".into()), TokenTree::Punct('+')]);
    let b = TokenStream::from_iter(vec![a.clone(), a.clone()]);
    println!("{} {}", a.inner.len(), b.inner.len());
    let mut c = TokenStream::default();
    c.extend(vec![TokenTree::Punct(';')]);
    c.extend(vec![b.clone()]);
    println!("{} {:?}", c.inner.len(), c.inner.first());
    let n = S::conv(vec![1u8, 2, 3]);
    let s = S::conv(vec!['h', 'i']);
    println!("{} {} {}", n + 1, s.len(), s);
}
