// A closure given to `unwrap_or_else` that uses a `&mut` capture only as the receiver of calls whose value goes
// nowhere (a statement's, a condition's): its value cannot hold the capture's loan, even of a type that may hold
// references (`Cow<'static, str>`), so the capture is free again after the call (schemars' SchemaGenerator find_ref).
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

type CowStr = Cow<'static, str>;

pub struct G {
    names: BTreeMap<u32, CowStr>,
    used: BTreeSet<CowStr>,
    path: String,
}

impl G {
    fn stripped(&self) -> &str {
        &self.path
    }
}

fn find(this: &mut G, uid: &u32, schema_name: fn() -> CowStr) -> String {
    let name = this.names.get(uid).cloned().unwrap_or_else(|| {
        let base_name = schema_name();
        let mut name = CowStr::Borrowed("");
        if this.used.contains(base_name.as_ref()) {
            for i in 2.. {
                name = format!("{base_name}{i}").into();
                if !this.used.contains(&name) {
                    break;
                }
            }
        } else {
            name = base_name;
        }
        this.used.insert(name.clone());
        this.names.insert(*uid, name.clone());
        name
    });
    format!("{}/{}", this.stripped(), name)
}

fn bump(this: &mut G, o: Option<CowStr>) -> String {
    let name = o.unwrap_or_else(|| {
        this.path.push('x');
        Cow::Borrowed("n")
    });
    format!("{}/{}", this.stripped(), name)
}

fn main() {
    let mut g = G { names: BTreeMap::new(), used: BTreeSet::new(), path: "#/defs".into() };
    println!("{}", find(&mut g, &1, || "A".into()));
    println!("{}", find(&mut g, &2, || "A".into()));
    println!("{}", find(&mut g, &1, || "B".into()));
    println!("{}", bump(&mut g, None));
    println!("{}", bump(&mut g, Some("s".into())));
}
