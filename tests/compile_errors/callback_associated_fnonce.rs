trait TagProducer {
    type Tag;
    fn produce(&mut self) -> Self::Tag;
}

impl<T, F: FnMut() -> T> TagProducer for F {
    type Tag = T;
    fn produce(&mut self) -> T { self() }
}

struct Notify<F>(F);

impl<T, F: TagProducer<Tag = T>> Notify<F> {
    fn new(tags: F) -> Self { Notify(tags) }
    fn take(&mut self) -> T { self.0.produce() }
}

fn main() {
    let tag = String::from("once");
    let emit = move || { drop(tag); 11u8 };
    let mut notify = Notify::new(emit);
    println!("{}", notify.take());
}
