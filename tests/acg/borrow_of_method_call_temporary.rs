// `vec.append(&mut sub.kids())`: the `&mut` borrows the call's temporary, not the receiver. The region check keys
// the receiver's autoref borrow (`&*sub`, which must outlive the returned `Vec<&Self>`) by the call's address too;
// that requirement is the receiver's, so the temporary's borrow is not taken to be stored where it outlives the
// function (clap_builder's `get_subcommands_containing`).
struct Arg {
    id: u32,
}

struct Cmd {
    name: u32,
    args: Vec<Arg>,
    subs: Vec<Cmd>,
}

impl Cmd {
    fn kids(&self) -> Vec<&Cmd> {
        self.subs.iter().collect()
    }

    fn containing(&self, arg: &Arg) -> Vec<&Self> {
        let mut vec = Vec::new();
        for sub in &self.subs {
            if sub.args.iter().any(|a| a.id == arg.id) {
                vec.push(sub);
                vec.append(&mut sub.containing(arg));
            }
        }
        vec
    }

    fn all_kids(&self, _arg: &Arg) -> Vec<&Cmd> {
        let mut vec = Vec::new();
        vec.append(&mut self.kids());
        vec
    }
}

fn kids_of<'a>(c: &'a Cmd, _arg: &Arg) -> Vec<&'a Cmd> {
    let mut vec = Vec::new();
    vec.append(&mut c.kids());
    vec
}

fn main() {
    let leaf = Cmd { name: 2, args: vec![Arg { id: 7 }], subs: vec![] };
    let mid = Cmd { name: 1, args: vec![Arg { id: 7 }], subs: vec![leaf] };
    let other = Cmd { name: 3, args: vec![], subs: vec![] };
    let root = Cmd { name: 0, args: vec![], subs: vec![mid, other] };
    let arg = Arg { id: 7 };
    println!("{:?}", root.containing(&arg).iter().map(|c| c.name).collect::<Vec<_>>());
    println!("{:?}", root.all_kids(&arg).iter().map(|c| c.name).collect::<Vec<_>>());
    println!("{:?}", kids_of(&root, &arg).iter().map(|c| c.name).collect::<Vec<_>>());
}
