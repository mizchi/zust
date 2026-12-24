use std::marker::PhantomData;

struct Task<T>(PhantomData<T>);
impl<T> Task<T> {
    fn new() -> Self {
        Task(PhantomData)
    }
}

trait Queue<T> {
    fn submit(&self, _: Task<T>) {
        println!("{}", std::mem::size_of::<T>());
    }
}
struct Immediate;
impl<T> Queue<T> for Immediate {}

struct Worker<Q>(Q);
impl<Q: Queue<u32>> Worker<Q> {
    fn run(&self) {
        let task = Task::new();
        self.0.submit(task);
    }
}

fn main() {
    Worker(Immediate).run();
}
