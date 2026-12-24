struct Group<'a> {
    name: &'a str,
    requires: Option<Vec<&'a str>>,
}
struct Parser<'a> {
    groups: Vec<Group<'a>>,
    required: Vec<&'a str>,
}
impl<'a> Parser<'a> {
    fn add_group(&mut self, group: Group<'a>, required: bool) {
        if required {
            self.required.push(group.name);
            if let Some(ref reqs) = group.requires {
                self.required.extend_from_slice(reqs);
            }
        }
        if self.groups.iter().any(|g| g.name == group.name) {
            let grp = self
                .groups
                .iter_mut()
                .find(|g| g.name == group.name)
                .unwrap();
            grp.requires = group.requires.clone();
        } else {
            self.groups.push(group);
        }
    }
}
fn main() {
    let mut p = Parser {
        groups: vec![],
        required: vec![],
    };
    p.add_group(
        Group {
            name: "a",
            requires: Some(vec!["b"]),
        },
        true,
    );
    println!("{} {}", p.required[1], p.groups[0].name);
}
