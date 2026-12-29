fn by_set<'a>(text: &'a str, set: &'a [char]) -> std::str::MatchIndices<'a, &'a [char]> {
    text.match_indices(set)
}

fn by_char(text: &str, ch: char) -> std::str::MatchIndices<'_, char> {
    text.match_indices(ch)
}

fn by_pred<F: FnMut(char) -> bool>(text: &str, pred: F) -> std::str::MatchIndices<'_, F> {
    text.match_indices(pred)
}

fn main() {
    let text = "ab文àbàa";
    println!("{:?}", by_set(text, &['文', 'à']).collect::<Vec<_>>());
    println!("{:?}", by_char(text, 'à').collect::<Vec<_>>());
    println!("{:?}", by_pred(text, |c| c == 'a').collect::<Vec<_>>());
}
