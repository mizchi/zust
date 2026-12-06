struct Arg { positional: bool }
impl Arg { fn is_positional(&self) -> bool { self.positional } }

struct MKeyMap { args: Vec<Arg> }
struct Command { args: MKeyMap }

impl Command {
    pub fn get_arguments(&self) -> impl Iterator<Item = &Arg> {
        self.args.args()
    }
    pub fn get_positionals(&self) -> impl Iterator<Item = &Arg> {
        self.get_arguments().filter(|a| a.is_positional())
    }
}

impl MKeyMap {
    pub fn args(&self) -> impl Iterator<Item = &Arg> {
        self.args.iter()
    }
}

fn main() {
    let command = Command { args: MKeyMap { args: vec![Arg { positional: true }, Arg { positional: false }] } };
    println!("{}", command.get_positionals().count());
}
