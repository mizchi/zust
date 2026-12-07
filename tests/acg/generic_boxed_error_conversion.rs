use std::{error::Error, fmt};

#[derive(Debug)]
struct Failure(u32);

impl fmt::Display for Failure {
    fn fmt(&self, writer: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(writer, "failure {}", self.0)
    }
}

impl Error for Failure {}

type Cause = Box<dyn Error + Send + Sync>;

fn wrap<C: Into<Cause>>(cause: C) -> Cause {
    cause.into()
}

fn main() {
    println!("{} {}", wrap(Failure(9)), wrap("text"));
}
