enum Position<'a> {
    Free,
    Impl { value: &'a String },
}
fn one(position: Position) -> bool {
    let show = || {
        if let Position::Impl { value } = position {
            println!("{}", value);
        }
    };
    show();
    matches!(position, Position::Free)
}
fn main() {
    println!("{}", one(Position::Free));
    println!(
        "{}",
        one(Position::Impl {
            value: &String::from("x")
        })
    );
}
