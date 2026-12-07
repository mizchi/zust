use std::{io, thread};

struct Job(String);

impl Job {
    fn name(&self) -> Option<&str> { Some(&self.0) }
    fn run(self) { assert_eq!(self.0, "done"); }
}

fn spawn(thread: Job) -> io::Result<()> {
    let mut builder = thread::Builder::new();
    if let Some(name) = thread.name() {
        builder = builder.name(name.to_owned());
    }
    builder.spawn(|| thread.run())?.join().unwrap();
    Ok(())
}

fn main() {
    spawn(Job(String::from("done"))).unwrap();
    println!("done");
}
