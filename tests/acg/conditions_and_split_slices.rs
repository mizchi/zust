trait Get {
    fn get() -> Self;
}
impl Get for bool {
    fn get() -> Self {
        true
    }
}
impl Get for u32 {
    fn get() -> Self {
        17
    }
}
struct Source;
impl Source {
    fn next<A: Get>(&mut self) -> Result<A, ()> {
        Ok(A::get())
    }
}
fn value(u: &mut Source) -> Result<u32, ()> {
    if u.next()? {
        while u.next()? {
            return Ok(u.next()?);
        }
    }
    Ok(0)
}

fn set(a: &mut [usize], b: &mut [usize]) {
    a[0] = 3;
    b[1] = 5;
}
fn read(a: &[u8], b: &[u8]) -> u8 {
    a[0] + b[0]
}
fn main() {
    println!("{}", value(&mut Source).unwrap());
    let mut items = vec![0; 4];
    let (a, b) = items.split_at_mut(2);
    set(a, b);
    println!("{:?}", items);
    let values = vec![9, 11];
    let (a, b) = values.split_at(1);
    println!("{}", read(a, b));
}
