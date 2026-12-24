// A range of a struct whose Deref target is a Vec, and a method of the slice it gives (globset's
// `self.tokens[start..].is_empty()` of `struct Tokens(Vec<Token>)` with `type Target = Vec<Token>`: "no method
// `is_empty` on type `[Token]`" before)
use std::ops::Deref;

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Literal(char),
    RecursivePrefix,
}

struct Tokens(Vec<Token>);

impl Deref for Tokens {
    type Target = Vec<Token>;
    fn deref(&self) -> &Vec<Token> {
        &self.0
    }
}

struct Glob {
    tokens: Tokens,
}

impl Glob {
    fn basename_tokens(&self) -> Option<&[Token]> {
        let start = match *self.tokens.get(0)? {
            Token::RecursivePrefix => 1,
            _ => return None,
        };
        if self.tokens[start..].is_empty() {
            return None;
        }
        for t in self.tokens[start..].iter() {
            if *t == Token::Literal('/') {
                return None;
            }
        }
        Some(&self.tokens[start..])
    }
}

struct Name(String);

impl Deref for Name {
    type Target = String;
    fn deref(&self) -> &String {
        &self.0
    }
}

fn main() {
    let globs = [
        Glob { tokens: Tokens(vec![Token::RecursivePrefix, Token::Literal('a'), Token::Literal('b')]) },
        Glob { tokens: Tokens(vec![Token::RecursivePrefix]) },
        Glob { tokens: Tokens(vec![Token::RecursivePrefix, Token::Literal('/')]) },
        Glob { tokens: Tokens(vec![Token::Literal('x')]) },
    ];
    for g in &globs {
        print!("{:?} ", g.basename_tokens().map(|ts| ts.len()));
    }
    println!("{} {:?}", globs[0].tokens[1..].len(), globs[0].tokens[2..].first());
    let n = Name("globset".to_string());
    println!("{} {}", n[4..].len(), n[..4].to_uppercase());
}
