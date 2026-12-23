#[derive(Debug, PartialEq)]
enum Outcome<T> {
    Done(T),
    Pending,
}

struct Pair(Option<u16>, Outcome<bool>);

const fn build() -> Pair {
    let opt = Some;
    let make = Outcome::Done;
    let both = Pair;
    let x = opt(17);
    let y = make(false);
    let pair = both(x, y);
    pair
}

const DIRECT: Pair = {
    let x = { Some }(17);
    let y = (*&Outcome::Done)(false);
    let both = [Pair][0](x, y);
    both
};

fn main() {
    let result = build();
    assert_eq!(result.0, DIRECT.0);
    assert_eq!(result.1, DIRECT.1);
    println!("{} {:?}", result.0.unwrap(), result.1);
}
