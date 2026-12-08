use std::fmt;

struct Word(String);

impl Word {
    fn new() -> Self {
        Self(String::new())
    }
}

impl fmt::Display for Word {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn push_word(target: &mut Word, calls: &mut u32) {
    *calls += 1;
    target.0.push_str("word");
}

macro_rules! make_word {
    ($count:ident) => {{
        let mut output = Word::new();
        push_word(&mut output, &mut $count);
        output
    }};
}

fn main() {
    let mut calls = 0;
    assert!(make_word!(calls).to_string() == "word");
    assert_eq!(calls, 1);
}
