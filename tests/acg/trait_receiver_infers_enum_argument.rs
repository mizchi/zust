use std::marker::PhantomData;

enum Job<B, T, E> {
    Pipe { body: B },
    Send { io: T, executor: E },
}

trait Exec<B, T>: Sized {
    fn execute(&mut self, job: Job<B, T, Self>);
}

struct Immediate(u32);
impl<B: Into<u32>, T> Exec<B, T> for Immediate {
    fn execute(&mut self, job: Job<B, T, Self>) {
        if let Job::Pipe { body } = job {
            self.0 += body.into();
        }
    }
}

struct Client<B, T, E> {
    executor: E,
    marker: PhantomData<(B, T)>,
}

impl<B, T, E: Exec<B, T>> Client<B, T, E> {
    fn start(&mut self, body: B) {
        self.executor.execute(Job::Pipe { body });
    }
}

fn main() {
    let mut client = Client::<u16, String, Immediate> { executor: Immediate(0), marker: PhantomData };
    client.start(42);
    assert_eq!(client.executor.0, 42);
}
