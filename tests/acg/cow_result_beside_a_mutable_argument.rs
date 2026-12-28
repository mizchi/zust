//! What a call returns holds what the lifetimes its result names borrow, not a `&mut` argument of another lifetime,
//! also where the result's one is a Cow's (toml's `document::document(&mut input, source, errors)`)
use std::borrow::Cow;

struct Tokens<'t> {
    items: &'t [u8],
}

impl<'t> Tokens<'t> {
    fn next(&mut self) -> Option<u8> {
        let (first, rest) = self.items.split_first()?;
        self.items = rest;
        Some(*first)
    }
}

#[derive(Debug)]
struct Spanned<T> {
    start: usize,
    value: T,
}

type Text<'i> = Cow<'i, str>;

#[derive(Debug)]
enum Value<'i> {
    Text(Text<'i>),
    Table(Table<'i>),
}

type Table<'i> = Vec<(Spanned<Text<'i>>, Spanned<Value<'i>>)>;

fn words<'i>(input: &mut Tokens<'_>, source: &'i str) -> Vec<Cow<'i, str>> {
    let mut words = vec![];
    let mut at = 0;
    while let Some(length) = input.next() {
        words.push(Cow::Borrowed(&source[at..at + length as usize]));
        at += length as usize;
    }
    words
}

fn table<'i>(input: &mut Tokens<'_>, source: &'i str) -> Spanned<Table<'i>> {
    let mut inner = vec![];
    for word in words(input, source) {
        inner.push((
            Spanned {
                start: 0,
                value: word.clone(),
            },
            Spanned {
                start: 1,
                value: Value::Text(word),
            },
        ));
    }
    let inner = Spanned {
        start: 4,
        value: Value::Table(inner),
    };
    Spanned {
        start: 2,
        value: vec![(
            Spanned {
                start: 3,
                value: "all".into(),
            },
            inner,
        )],
    }
}

fn parse_words(source: &str) -> Vec<Cow<'_, str>> {
    let lengths = vec![1, source.len() as u8 - 1];
    let mut input = Tokens { items: &lengths };
    let words = words(&mut input, source);
    words
}

fn parse<'i>(source: &'i str) -> Spanned<Table<'i>> {
    let lengths = vec![1, 2];
    let mut input = Tokens { items: &lengths };
    let table = table(&mut input, source);
    table
}

fn main() {
    let source = String::from("abc");
    println!("{:?}", parse_words(&source));
    println!("{:?}", parse(&source));
}
