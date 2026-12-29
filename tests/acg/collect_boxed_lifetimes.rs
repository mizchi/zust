trait Part<'a> {
    fn read(&self) -> &'a str;
}
struct Data<'a>(&'a str);
impl<'a> Part<'a> for Data<'a> {
    fn read(&self) -> &'a str {
        self.0
    }
}
trait Source {
    fn part<'a>(&'a self, n: usize) -> Result<Box<dyn Part<'a> + 'a>, ()>;
}
impl Source for String {
    fn part<'a>(&'a self, n: usize) -> Result<Box<dyn Part<'a> + 'a>, ()> {
        Ok(Box::new(Data(&self[n..])))
    }
}
fn print_parts(src: &dyn Source) -> Result<(), ()> {
    let indices = vec![0usize, 1];
    let contents = indices
        .iter()
        .map(|&n| src.part(n))
        .collect::<Result<Vec<Box<dyn Part<'_>>>, ()>>()?;
    for p in &contents {
        println!("{}", p.read());
    }
    let direct = indices
        .iter()
        .map(|&n| src.part(n).unwrap())
        .collect::<Vec<Box<dyn Part<'_>>>>();
    println!("{}", direct[1].read());
    Ok(())
}
fn main() {
    let s = String::from("hello");
    print_parts(&s).unwrap();
}
