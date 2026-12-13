use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

trait Poller {
    fn start(&self) -> bool;
}

struct Helper<Make, Task> {
    make: Make,
    pending: Option<Task>,
}

impl<Make, Task> Helper<Make, Task> {
    fn new(make: Make) -> Self {
        Self { make, pending: None }
    }
}

impl<Make, Task> Poller for Helper<Make, Task>
where
    Make: Fn() -> Task + Send + Sync + 'static,
    Task: Future<Output = String> + Send + Sync + 'static,
{
    fn start(&self) -> bool {
        let _task = (self.make)();
        self.pending.is_none()
    }
}

fn poller(input: Arc<String>) -> Pin<Box<dyn Poller>> {
    Box::pin(Helper::new(move || {
        let input = input.clone();
        async move { input.as_str().to_owned() }
    }))
}

fn main() {
    let driver = poller(Arc::new(String::from("work")));
    assert!(driver.as_ref().get_ref().start());
}
