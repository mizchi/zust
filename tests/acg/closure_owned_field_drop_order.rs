struct Field(&'static str);
impl Drop for Field {
    fn drop(&mut self) {
        println!("{}", self.0);
    }
}
struct State {
    endpoint: Field,
    remaining: Field,
}
fn main() {
    let state = State { endpoint: Field("endpoint"), remaining: Field("remaining") };
    let closure = || drop(state.endpoint);
    println!("before");
    closure();
    println!("after");
    drop(state.remaining);
}
