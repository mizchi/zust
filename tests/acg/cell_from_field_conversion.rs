use std::cell::RefCell;
struct State {
    current: String,
}
struct History {
    state: RefCell<State>,
}
impl History {
    fn new(input: &str) -> Self {
        // Both conversion targets are supplied by fields in separate items.
        Self {
            state: State {
                current: input.parse().unwrap(),
            }
            .into(),
        }
    }
}
fn main() {
    let history = History::new("first");
    history.state.borrow_mut().current.push_str(" view");
    println!("{}", history.state.borrow().current);
}
