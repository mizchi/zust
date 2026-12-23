// A callback that reborrows through the shared reference it is given (`|v| &**v`
// of a `&&'a T`) returns that `&'a T`, not a loan of what the receiver borrows:
// the receiver's owner can be borrowed mutably while the result is used.
use std::collections::HashMap;

struct Info {
    n: u32,
}

struct Compiler<'a> {
    groups: HashMap<usize, &'a Info>,
    root: &'a Info,
    list: Vec<&'a Info>,
    visited: Vec<u32>,
}

impl<'a> Compiler<'a> {
    fn visit(&mut self, info: &Info) {
        self.visited.push(info.n);
    }

    fn call(&mut self, group: usize) {
        let target = if group == 0 { Some(self.root) } else { self.groups.get(&group).map(|v| &**v) };
        if let Some(target) = target {
            self.visited.push(group as u32);
            self.visit(target);
        }
    }

    fn first(&mut self) {
        let first = self.list.first().map(|v| &**v);
        if let Some(info) = first {
            self.visit(info);
            self.visit(info);
        }
    }
}

fn main() {
    let root = Info { n: 10 };
    let one = Info { n: 11 };
    let mut groups = HashMap::new();
    groups.insert(1, &one);
    let mut c = Compiler { groups, root: &root, list: vec![&one, &root], visited: vec![] };
    c.call(0);
    c.call(1);
    c.call(2);
    c.first();
    println!("{:?}", c.visited);
}
