struct Problem(String);
impl From<String> for Problem {
    fn from(value: String) -> Self {
        Self(value)
    }
}

struct Reactor(Option<Problem>);
struct Item(u8);

impl Reactor {
    fn handle(&mut self, pending: Result<(), String>) -> Result<(), Problem> {
        pending.map_err(|error| self.0.take().unwrap_or_else(|| error.into()))
    }
}

fn run<R>(callback: impl FnOnce() -> R) -> R {
    callback()
}

fn main() {
    let mut reactor = Reactor(Some(Problem("primary".to_string())));
    for expected in ["primary", "fallback"] {
        match reactor.handle(Err("fallback".to_string())) {
            Ok(()) => panic!("expected error"),
            Err(Problem(message)) => assert_eq!(message, expected),
        }
    }
    let items = vec![1u8, 2, 3];
    let array: [u8; 3] = run(|| items.try_into().unwrap());
    assert_eq!(array, [1, 2, 3]);

    let items = vec![Item(7)];
    let array: [Item; 1] = run(|| match items.try_into() {
        Ok(array) => array,
        Err(_) => panic!("wrong length"),
    });
    assert_eq!(array[0].0, 7);
}
