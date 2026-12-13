use std::pin::Pin;

trait Task: 'static {}
struct Job;
impl Task for Job {}

impl dyn Task {
    fn code(self: Pin<&mut Self>) -> u8 {
        7
    }
}

fn run(task: Pin<&mut dyn Task>) -> u8 {
    task.code()
}

fn main() {
    let mut job = Job;
    let view: &mut dyn Task = &mut job;
    let pinned = unsafe { Pin::new_unchecked(view) };
    assert_eq!(run(pinned), 7);
}
