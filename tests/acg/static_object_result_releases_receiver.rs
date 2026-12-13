use std::pin::Pin;

trait Action<I> {
    type Task;
    fn launch(&mut self, input: I) -> Self::Task;
}

enum State<S: Action<I>, I> {
    Ready(S, Option<I>),
    Done(S::Task),
}

enum Projection<'a, S, I> {
    Ready(&'a mut S, &'a mut Option<I>),
    Done,
}

impl<S: Action<I>, I> State<S, I> {
    fn project<'a>(self: Pin<&'a mut Self>) -> Projection<'a, S, I> {
        match unsafe { self.get_unchecked_mut() } {
            Self::Ready(service, input) => Projection::Ready(service, input),
            Self::Done(_) => Projection::Done,
        }
    }
}

fn launch<S: Action<I>, I>(mut state: Pin<&mut State<S, I>>) {
    if let Projection::Ready(service, input) = state.as_mut().project() {
        let task = service.launch(input.take().unwrap());
        state.set(State::Done(task));
    }
}

trait Completion {
    type Output;
    fn complete(&self) -> Self::Output;
}

impl Completion for u16 {
    type Output = u16;
    fn complete(&self) -> u16 { *self }
}

type Task<'a, O> = Box<dyn Completion<Output = O> + 'a>;
struct Boxed<I, O>(Box<dyn Action<I, Task = Task<'static, O>>>);

impl<I, O> Action<I> for Boxed<I, O> {
    type Task = Task<'static, O>;

    fn launch(&mut self, input: I) -> Self::Task {
        self.0.launch(input)
    }
}

struct Answer;
impl Action<u8> for Answer {
    type Task = Task<'static, u16>;

    fn launch(&mut self, input: u8) -> Self::Task {
        Box::new(u16::from(input))
    }
}

fn main() {
    let mut state = State::Ready(Boxed::<u8, u16>(Box::new(Answer)), Some(42u8));
    launch(Pin::new(&mut state));
    let State::Done(task) = state else { panic!("missing task") };
    println!("{}", task.complete());
}
