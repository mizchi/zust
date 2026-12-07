use std::borrow::Cow;

fn find_delimiter(input: Cow<'_, str>) -> (Option<usize>, usize) {
    let mut calls = 0;
    let is_delimiter = |c| {
        calls += 1;
        matches!(c, '#' | '/')
    };
    let found = input.find(is_delimiter);
    (found, calls)
}

fn contains_slash(input: &str) -> bool {
    let is_slash = |c| matches!(c, '/');
    input.contains(is_slash)
}

fn main() {
    println!("{:?}", find_delimiter(Cow::Borrowed("é/b")));
    println!("{:?}", find_delimiter(Cow::Owned(String::from("only"))));
    println!("{} {}", contains_slash("a/b"), contains_slash("ab"));
}
