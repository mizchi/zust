struct Kind(u8, &'static str);

impl Kind {
    const SPAN_BIT: u8 = 1 << 1;
    const NAME: &'static str = "Self::SPAN_BIT";
    const SPAN: Kind = Kind(Self::SPAN_BIT, Self::NAME);
}

static META: Kind = Kind::SPAN;

fn main() {
    println!("{} {}", META.0, META.1);
}
