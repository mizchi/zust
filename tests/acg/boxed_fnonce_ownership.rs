struct Resource(u32);
impl Drop for Resource {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn value(resource: &Resource) -> u32 {
    resource.0
}
fn main() {
    let resource = Resource(1);
    let concrete = Box::new(move || resource);
    let result = (*concrete)();
    println!("received {}", result.0);
    drop(result);

    let resource = Resource(2);
    let borrowed: Box<dyn Fn() -> u32> = Box::new(move || value(&resource));
    let consumed: Box<dyn FnOnce() -> u32> = borrowed;
    println!("called {}", consumed());

    let resource = Resource(3);
    let mut counter = 0;
    let borrowed: Box<dyn FnMut() -> u32> = Box::new(move || {
        counter += 1;
        value(&resource) + counter
    });
    let consumed: Box<dyn FnOnce() -> u32> = borrowed;
    println!("called {}", consumed());
}
