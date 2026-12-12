use std::sync::Arc;

struct State(Arc<[u8]>);
struct Input(Vec<u8>);

impl std::ops::Deref for Input {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.0.as_slice()
    }
}

fn to_state(input: &Input) -> State {
    State(Arc::from(&**input))
}

fn main() {
    let state = to_state(&Input(vec![1, 2]));
    assert_eq!(&*state.0, &[1, 2]);
    let strings = vec![String::from("a"), String::from("b")];
    let slice = Arc::from(strings.as_slice());
    let _: Arc<[String]> = slice;
}
