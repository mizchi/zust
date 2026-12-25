use std::marker::PhantomData;
struct Reader<'a>(&'a str);
trait Read<'a>: Sized {
    fn read(r: &mut Reader<'a>) -> Self;
}
impl<'a> Read<'a> for &'a str {
    fn read(r: &mut Reader<'a>) -> Self {
        r.0
    }
}
struct Items<'a, 'me, T>(&'me mut Reader<'a>, PhantomData<T>);
impl<'a, T> Iterator for Items<'a, '_, T>
where
    T: Read<'a>,
{
    type Item = Result<T, ()>;
    fn next(&mut self) -> Option<Self::Item> {
        None
    }
}
impl<'a> Reader<'a> {
    fn read_iter<'me, T: Read<'a>>(
        &'me mut self,
        n: usize,
        label: &str,
    ) -> Result<Items<'a, 'me, T>, ()> {
        Ok(Items(self, PhantomData))
    }
    fn read(&mut self) -> &'a str {
        self.0
    }
}
fn collect<'a>(r: &mut Reader<'a>) -> Result<(Vec<&'a str>, &'a str), ()> {
    let xs = r.read_iter(1, "items")?.collect::<Result<_, _>>()?;
    let y = r.read();
    Ok((xs, y))
}
fn main() {
    println!("{:?}", collect(&mut Reader("a")));
}
