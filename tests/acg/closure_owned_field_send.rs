use std::rc::Rc;

struct State {
    endpoint: String,
    local: Rc<()>,
}

fn take_send<F: FnOnce() -> String + Send>(callback: F) -> String { callback() }

fn main() {
    let state = State { endpoint: String::from("listener"), local: Rc::new(()) };
    let endpoint = take_send(move || state.endpoint);
    assert_eq!(Rc::strong_count(&state.local), 1);
    println!("{endpoint}");
}
