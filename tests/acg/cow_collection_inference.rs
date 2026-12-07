use std::borrow::Cow;

fn as_text(text: &str, converted: bool) -> Cow<'_, str> {
    let result;
    if converted {
        result = Cow::Owned(text.chars().collect());
    } else {
        result = Cow::Borrowed(text);
    }
    result
}

fn as_slice(chars: &[char], converted: bool) -> Cow<'_, [char]> {
    let result;
    if converted {
        result = Cow::Owned(chars.iter().copied().collect());
    } else {
        result = Cow::Borrowed(chars);
    }
    result
}

fn main() {
    println!("{} {}", as_text("alpha", true), as_text("beta", false));
    println!("{:?} {:?}", as_slice(&['x', 'y'], true), as_slice(&['z'], false));
}
