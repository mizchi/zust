#[derive(Clone, Debug, PartialEq)]
struct Id(String);
struct Arg { id: Id, hide: bool }
impl Arg { fn get_id(&self) -> &Id { &self.id } }
struct Cmd { args: Vec<Arg>, groups: Vec<Arg> }
impl Cmd {
    fn get_arguments(&self) -> impl Iterator<Item = &Arg> { self.args.iter() }
    fn get_groups(&self) -> impl Iterator<Item = &Arg> { self.groups.iter() }
    fn find(&self, id: &Id) -> Option<&Arg> { self.args.iter().find(|a| &a.id == id) }
}
fn one(c: &Cmd) -> Vec<Id> {
    let args = c.get_arguments().map(|a| a.get_id().clone());
    let groups = c.get_groups().map(|g| g.get_id().clone());
    args.chain(groups).collect()
}
fn two(c: &Cmd, m: &Vec<(Id, u8)>, raw: Vec<Id>) -> Vec<Id> {
    m.iter()
        .filter(|(_, x)| *x > 0)
        .map(|(n, _)| n)
        .filter(|n| c.find(n).map(|a| !a.hide).unwrap_or_default())
        .cloned()
        .chain(raw)
        .collect()
}
fn three(c: &Cmd, used: Vec<Id>) -> Vec<Id> {
    used.iter()
        .filter_map(|key| c.find(key))
        .flat_map(|arg| std::iter::once(&arg.id))
        .filter(|key| !used.contains(key))
        .chain(used.iter())
        .cloned()
        .collect()
}
fn main() {
    let c = Cmd { args: vec![Arg { id: Id("a".into()), hide: false }, Arg { id: Id("h".into()), hide: true }], groups: vec![Arg { id: Id("g".into()), hide: false }] };
    println!("{:?}", one(&c));
    let m = vec![(Id("a".into()), 1), (Id("h".into()), 1), (Id("z".into()), 0)];
    println!("{:?}", two(&c, &m, vec![Id("r".into())]));
    println!("{:?}", three(&c, vec![Id("a".into())]));
}
