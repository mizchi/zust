struct Sub { name: String, aliases: Vec<String> }
struct Cmd { subs: Vec<Sub> }
impl Cmd {
    fn possible(&self, arg: Result<&str, &str>) -> Option<&str> {
        let arg = arg.ok()?;
        let mut iter = self.subs.iter().filter_map(|s| {
            if s.name.starts_with(arg) {
                return Some(s.name.as_str());
            }
            s.aliases.iter().map(|a| a.as_str()).find(|a| a.starts_with(arg))
        });
        if let name @ Some(_) = iter.next() {
            if iter.next().is_none() {
                return name;
            }
        }
        None
    }
    fn conflicts(&self, arg: &Sub) -> Vec<&Sub> {
        arg.aliases.iter().map(|id| {
            self.subs.iter().chain(self.containing(arg).into_iter()).find(|s| &s.name == id).expect("x")
        }).collect()
    }
    fn containing(&self, arg: &Sub) -> Vec<&Sub> {
        self.subs.iter().filter(|s| s.name == arg.name).collect()
    }
}
fn main() {
    let c = Cmd { subs: vec![Sub { name: "test".into(), aliases: vec!["tt".into()] }, Sub { name: "tt".into(), aliases: vec![] }] };
    println!("{:?}", c.possible(Ok("te")));
    let a = Sub { name: "q".into(), aliases: vec!["tt".into()] };
    println!("{:?}", c.conflicts(&a).iter().map(|s| &s.name).collect::<Vec<_>>());
}
