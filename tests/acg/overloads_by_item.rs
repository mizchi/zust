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

// (the same through a generic receiver, whose own parameter is not known when the impl is picked)
struct W<T>(T);

impl<T> Conv<u8> for W<T> {
    type Out = u32;
    fn conv<I: IntoIterator<Item = u8>>(it: I) -> u32 {
        it.into_iter().map(|b| b as u32 * 10).sum()
    }
}

impl<T> Conv<char> for W<T> {
    type Out = String;
    fn conv<I: IntoIterator<Item = char>>(it: I) -> String {
        let s: String = it.into_iter().collect();
        s.chars().rev().collect()
    }
}

trait Shout<A> {
    type Out;
    fn shout<I: IntoIterator<Item = A>>(&self, it: I) -> Self::Out;
}

impl<T> Shout<u8> for W<T> {
    type Out = u32;
    fn shout<I: IntoIterator<Item = u8>>(&self, it: I) -> u32 {
        it.into_iter().map(|b| b as u32).sum()
    }
}

impl<T> Shout<char> for W<T> {
    type Out = String;
    fn shout<I: IntoIterator<Item = char>>(&self, it: I) -> String {
        it.into_iter().map(|c| c.to_ascii_uppercase()).collect()
    }
}

// (an Item of another trait of the argument's type is not its IntoIterator::Item)
trait Other {
    type Item;
    fn other(&self) -> usize;
}

impl Other for Vec<u8> {
    type Item = char;
    fn other(&self) -> usize {
        self.len()
    }
}

// (a call that names the trait, `Tag::tag(&w, v)` / `<W<u8> as Tag<char>>::tag(&w, v)`, of impls whose results are of
// one type: the impl is the one of v's Item, not the trait's first)
trait Tag<A> {
    fn tag<I: IntoIterator<Item = A>>(&self, it: I) -> usize;
}

impl<T> Tag<u8> for W<T> {
    fn tag<I: IntoIterator<Item = u8>>(&self, it: I) -> usize {
        it.into_iter().count()
    }
}

impl<T> Tag<char> for W<T> {
    fn tag<I: IntoIterator<Item = char>>(&self, it: I) -> usize {
        it.into_iter().count() * 10
    }
}

// (impls for `&Bag` and for `&mut Bag` of other Items: a `&mut Bag` argument's Item is the second's, with no
// coercion to `&Bag`)
struct Bag(Vec<u8>);

impl<'a> IntoIterator for &'a Bag {
    type Item = u8;
    type IntoIter = std::vec::IntoIter<u8>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.clone().into_iter()
    }
}

impl<'a> IntoIterator for &'a mut Bag {
    type Item = char;
    type IntoIter = std::vec::IntoIter<char>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(|&b| b as char).collect::<Vec<char>>().into_iter()
    }
}

trait Kind<A> {
    fn kind<I: IntoIterator<Item = A>>(it: I) -> &'static str;
}

impl Kind<u8> for S {
    fn kind<I: IntoIterator<Item = u8>>(_: I) -> &'static str {
        "bytes"
    }
}

impl Kind<char> for S {
    fn kind<I: IntoIterator<Item = char>>(_: I) -> &'static str {
        "chars"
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
    let w = W(0u8);
    let up = w.shout(vec!['h', 'i']);
    let sum = w.shout(vec![1u8, 2]);
    println!("{} {} {}", up.len(), up, sum + 1);
    let wn = <W<u8>>::conv(vec![1u8, 2]);
    let ws = <W<u8>>::conv(vec!['a', 'b']);
    println!("{} {}", wn + 1, ws);
    let v: Vec<u8> = vec![3, 4];
    println!("{} {}", v.other(), w.shout(v) + 1);
    println!("{} {} {} {}", w.tag(vec!['a']), Tag::tag(&w, vec!['a', 'b']), Tag::tag(&w, vec![1u8]), <W<u8> as Tag<char>>::tag(&w, vec!['c']));
    let mut bag = Bag(vec![b'o', b'k']);
    println!("{} {} {}", S::kind(&bag), S::kind(&mut bag), bag.0.len());
}
