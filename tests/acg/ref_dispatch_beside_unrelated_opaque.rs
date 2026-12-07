trait Name {
    fn name(&self) -> u32;
}

struct Concrete(u32);

impl Name for Concrete {
    fn name(&self) -> u32 { self.0 }
}

impl<T: Name + ?Sized> Name for &T {
    fn name(&self) -> u32 { (**self).name() + 100 }
}

trait Parser {
    type Output;
}

impl<T: Copy> Parser for T {
    type Output = ();
}

fn hide_parser<T: Copy>(value: T) -> impl Parser<Output = ()> {
    value
}

trait Wrap {
    fn wrap(&self) -> (&Self, bool) { (self, false) }
}

impl<T: ?Sized> Wrap for T {}

fn main() {
    let amount = Concrete(42);
    let (amount, marker) = amount.wrap();
    println!("{} {} {marker}", amount.name(), (&&*amount).name());
    let _ = hide_parser(amount);
}
