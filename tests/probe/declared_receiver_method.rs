trait Name {
    fn name(&self) -> &'static str;
}

trait Pick<A> {
    fn pick(&self, value: A) -> u8;
}

struct U;

impl U {
    fn name(&self) -> &'static str { "inherent" }
    fn pick(&self, _: u16) -> u8 { 7 }
}
impl Name for U {
    fn name(&self) -> &'static str { "trait" }
}
impl Pick<u8> for U {
    fn pick(&self, _: u8) -> u8 { 3 }
}
impl Pick<u16> for U {
    fn pick(&self, _: u16) -> u8 { 5 }
}

fn name<T: Name>(value: &T) -> &'static str {
    let alias = value;
    alias.name()
}

fn double_ref<T: Name>(value: &&T) -> &'static str {
    value.name()
}

fn pick<T: Pick<u16>>(value: &T) -> u8 {
    value.pick(2)
}

fn shadow<T: Name>(value: &T) -> &'static str {
    let value = U;
    value.name()
}

fn main() {
    let u = U;
    println!("{} {} {} {}", name(&u), double_ref(&&u), shadow(&u), u.name());
    println!("{} {} {}", pick(&u), <U as Pick<u8>>::pick(&u, 2), u.pick(2));
}
