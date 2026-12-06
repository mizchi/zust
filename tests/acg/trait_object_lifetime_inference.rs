trait Static: 'static {}
trait Subscriber: Static {
    fn value(&self) -> u32;
}
trait Note {
    fn value(&self) -> u32;
}
struct Number(u32);
impl Static for Number {}
impl Subscriber for Number {
    fn value(&self) -> u32 { self.0 }
}
impl Note for Number {
    fn value(&self) -> u32 { self.0 }
}
impl dyn Subscriber {
    fn result(&self) -> u32 { self.value() }
}
fn dispatch(observer: &dyn Subscriber) -> u32 {
    <dyn Subscriber>::result(observer)
}
fn read(note: &(dyn Note + 'static)) -> u32 {
    note.value()
}
fn erase_send(note: &(dyn Note + Send + 'static)) -> u32 {
    read(note as &dyn Note)
}
fn main() {
    println!("{} {}", dispatch(&Number(17)), erase_send(&Number(19)));
}
