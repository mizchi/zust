struct Cmd {
    name: String,
}
struct Parser {
    cmds: Vec<Cmd>,
}
impl Parser {
    fn find(&self, arg: &str) -> (bool, Option<&str>) {
        let v = self
            .cmds
            .iter()
            .filter(|s| s.name.starts_with(arg))
            .map(|sc| &sc.name)
            .collect::<Vec<_>>();
        for sc in &v {
            if sc.as_str() == arg {
                return (true, Some(sc));
            }
        }
        if v.len() == 1 {
            return (true, Some(v[0]));
        }
        (false, None)
    }
}
fn first(xs: &[Vec<u32>]) -> Option<&[u32]> {
    let v = xs.iter().collect::<Vec<_>>();
    for sc in &v {
        return Some(sc);
    }
    None
}
fn main() {
    let p = Parser {
        cmds: vec![Cmd {
            name: "start".to_string(),
        }],
    };
    println!(
        "{} {}",
        p.find("start").1.unwrap(),
        p.find("sta").1.unwrap()
    );
    println!("{}", first(&[vec![6]]).unwrap()[0]);
}
