// A slice iterator only points at its elements: its drop uses no loan, whatever the elements' drops are
// (clap_builder's MKeyMap::remove_by_name, of an Arg that holds a Box<dyn ..>)
struct Arg {
    id: String,
    parser: Option<Box<dyn Fn(&str) -> usize>>,
}

struct Keys {
    args: Vec<Arg>,
}

impl Keys {
    fn remove_by_name(&mut self, name: &str) -> Option<Arg> {
        self.args.iter().position(|arg| arg.id == name).map(|i| self.args.remove(i))
    }

    fn bump(&mut self) -> usize {
        self.args.len()
    }

    fn count_then_bump(&mut self) -> usize {
        let mut total = 0;
        for _ in 0..2 {
            let n = self.bump();
            let any = self.args.iter().any(|a| a.parser.is_some());
            total += n + any as usize;
        }
        total
    }
}

fn main() {
    let mut k = Keys {
        args: vec![
            Arg { id: "a".to_string(), parser: None },
            Arg { id: "b".to_string(), parser: Some(Box::new(|s: &str| s.len())) },
        ],
    };
    println!("{}", k.count_then_bump());
    let b = k.remove_by_name("b").unwrap();
    println!("{} {}", b.id, b.parser.map_or(0, |p| p("xyz")));
    println!("{}", k.remove_by_name("z").is_none());
    println!("{}", k.args.len());
}
