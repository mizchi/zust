use std::pin::Pin;

trait Run {
    fn run(self: Pin<Box<Self>>);
}

struct Task;
impl Run for Task {
    fn run(self: Pin<Box<Self>>) {}
}

fn main() {
    let task: Pin<Box<dyn Run>> = Box::pin(Task);
    task.run();
    task.run();
}
