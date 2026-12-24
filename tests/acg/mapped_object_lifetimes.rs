trait Arg<'a, 'b> {
    fn num(&self) -> u32;
}
impl<'a, 'b> Arg<'a, 'b> for u32 {
    fn num(&self) -> u32 {
        *self
    }
}
fn as_arg<'a, 'b, T: Arg<'a, 'b>>(t: &T) -> &dyn Arg<'a, 'b> {
    t
}
fn show<'b: 'd, 'c: 'd, 'd, I: 'd>(args: I)
where
    I: Iterator<Item = &'d dyn Arg<'b, 'c>>,
{
    for arg in args {
        println!("{}", arg.num());
    }
}
fn main() {
    show([3u32, 4].iter().map(as_arg));
}
