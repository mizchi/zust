trait Tr<'a> {
    fn foo();
}
impl<'a, T: 'a> Tr<'a> for Vec<T> {
    fn foo()
    where
        Self: 'a,
    {
    }
}
trait Tr2<'a> {
    fn foo();
}
impl<'a> Tr2<'a> for () {
    fn foo()
    where
        String: 'a,
    {
    }
}
trait Other<'a> {
    fn run();
}
impl<'a, T: 'a> Other<'a> for Vec<T> {
    fn run()
    where
        Vec<T>: 'a,
    {
    }
}
fn main() {
    <Vec<u8> as Tr>::foo();
    <() as Tr2>::foo();
    println!("ok");
}
