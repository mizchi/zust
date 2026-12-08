struct Lt(u8);

impl Default for Lt {
    fn default() -> Self {
        Lt(7)
    }
}

macro_rules! Token {
    [<] => { Lt };
}

fn different_default() -> Lt {
    Lt(9)
}

fn main() {
    let default = different_default;
    let mut token: Option<Lt> = None;
    let item: fn() -> Lt = <Lt>::default;
    println!(
        "{} {} {}",
        token.get_or_insert_with(<Token![<]>::default).0,
        item().0,
        default().0
    );
}
