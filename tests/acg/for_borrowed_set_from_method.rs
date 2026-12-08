use std::collections::BTreeSet;

trait ToTokens {}
trait Repetition {
    fn next(&self) -> Option<&Self> { Some(self) }
}
impl<T: ToTokens + ?Sized> Repetition for T {}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Name(u32);

struct Attrs {
    aliases: BTreeSet<Name>,
}

impl Attrs {
    fn aliases(&self) -> &BTreeSet<Name> {
        &self.aliases
    }
}

fn main() {
    let mut aliases = BTreeSet::new();
    aliases.insert(Name(42));
    aliases.insert(Name(7));
    let attrs = Attrs { aliases };
    for name in attrs.aliases() {
        let name: &Name = name;
        println!("{}", name.0);
    }
    println!("{}", attrs.aliases().len());
}
