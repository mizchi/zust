// `?` converts the error with `From::from` only: another trait's `fn from(e: E1) -> Self` of the same shape, impl'd
// first, is no conversion (#347's review), nor is the first `from` of the group
#[derive(Debug)]
struct E1;
#[derive(Debug)]
struct E2;
#[derive(Debug)]
struct App(u32);
trait Other {
    fn from(e: E1) -> Self;
}
impl Other for App {
    fn from(_: E1) -> App {
        App(1)
    }
}
impl From<E2> for App {
    fn from(_: E2) -> App {
        App(3)
    }
}
impl From<E1> for App {
    fn from(_: E1) -> App {
        App(2)
    }
}
fn f1() -> Result<(), E1> {
    Err(E1)
}
fn f2() -> Result<(), E2> {
    Err(E2)
}
fn g1() -> Result<(), App> {
    f1()?;
    Ok(())
}
fn g2() -> Result<(), App> {
    f2()?;
    Ok(())
}
fn main() {
    println!("{:?}", g1());
    println!("{:?}", g2());
    println!("{:?}", <App as Other>::from(E1));
}
