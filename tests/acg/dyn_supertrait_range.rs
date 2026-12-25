trait Arg<'a> {
    fn num_vals(&self) -> Option<u64>;
}
trait Ext<'a>: Arg<'a> {}
impl<'a> Ext<'a> for Flag {}
struct Flag;
impl<'a> Arg<'a> for Flag {
    fn num_vals(&self) -> Option<u64> {
        Some(3)
    }
}
fn show<'a>(arg: &dyn Ext<'a>) {
    if let Some(num) = arg.num_vals() {
        let mut it = (0..num).peekable();
        while let Some(_) = it.next() {
            print!("a");
            if it.peek().is_some() {
                print!("-");
            }
        }
        println!();
    }
}
fn main() {
    show(&Flag);
}
