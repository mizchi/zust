struct ThreadId<C>(u32, std::marker::PhantomData<C>);
impl<C> ThreadId<C> {
    fn new(id: u32) -> ThreadId<C> { ThreadId(id, std::marker::PhantomData) }
}
fn current<C>(id: Option<u32>) -> ThreadId<C> {
    if let Some(id) = id.map(ThreadId::new) {
        return id;
    }
    ThreadId::new(0)
}
fn main() {
    println!("{} {}", current::<u8>(Some(29)).0, current::<u8>(None).0);
}
