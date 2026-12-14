struct State { endpoint: String }
impl Drop for State { fn drop(&mut self) {} }

fn main() {
    let state = State { endpoint: String::from("listener") };
    let consume = || state.endpoint;
    drop(consume());
}
