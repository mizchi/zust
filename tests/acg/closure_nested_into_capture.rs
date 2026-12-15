struct Problem(String);
impl From<String> for Problem {
    fn from(value: String) -> Self {
        Self(value)
    }
}

struct Reactor(Option<Problem>);

impl Reactor {
    fn handle(&mut self, pending: Result<(), String>) -> Result<(), Problem> {
        pending.map_err(|error| self.0.take().unwrap_or_else(|| error.into()))
    }
}

fn main() {
    let mut reactor = Reactor(Some(Problem("primary".to_string())));
    for expected in ["primary", "fallback"] {
        match reactor.handle(Err("fallback".to_string())) {
            Ok(()) => panic!("expected error"),
            Err(Problem(message)) => assert_eq!(message, expected),
        }
    }
}
