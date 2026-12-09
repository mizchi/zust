// A closure that writes a captured String (clone_from / assignment) and returns a Command, which holds no
// reference of it: the Option it is mapped into does not keep the capture's loan (cc's find_tool)
use std::process::Command;
struct B { t: Option<(String, Vec<String>)> }
impl B {
    fn cmd(&self, s: &str) -> Command { Command::new(s) }
    fn env_tool(&self) -> Option<(String, Vec<String>)> { self.t.clone() }
    fn f(&self, os: &str) -> (Option<Command>, String, bool) {
        let mut name = String::new();
        let mut any_args = false;
        let tool_opt: Option<Command> = self
            .env_tool()
            .map(|(tool, args)| {
                name.clone_from(&tool);
                any_args = !args.is_empty();
                let mut cmd = self.cmd(&tool);
                cmd.args(args);
                cmd
            })
            .or_else(|| {
                if os == "e" {
                    name = format!("em{}", os);
                    Some(self.cmd(&name))
                } else {
                    None
                }
            });
        (tool_opt, name, any_args)
    }
}
fn main2() {
    let b = B { t: Some(("cc".into(), vec!["-x".into()])) };
    let (c, n, a) = b.f("e");
    println!("{} {} {}", c.is_some(), n, a);
}

fn a3(o: Option<String>) -> (Option<Command>, String) {
    let mut name = String::new();
    let t = o.map(|tool| { name.clone_from(&tool); Command::new(&tool) });
    (t, name)
}
fn b3(o: Option<String>) -> (Option<usize>, String) {
    let mut name = String::new();
    let t = o.map(|tool| { name.clone_from(&tool); tool.len() });
    (t, name)
}
fn c3(o: Option<String>) -> (Option<Command>, String) {
    let mut name = String::new();
    let t = o.map(|tool| { name = tool.clone(); Command::new(&tool) });
    (t, name)
}
fn d3(o: Option<String>) -> (Option<Command>, usize) {
    let name = String::from("x");
    let t = o.map(|tool| { let _ = name.len(); Command::new(&tool) });
    (t, name.len())
}
fn main3() { println!("{:?} {:?} {:?} {:?}", a3(None).1, b3(None).1, c3(None).1, d3(None).1); }

fn f2(b: &B, o: Option<Command>) -> (Option<Command>, String) {
    let mut name = String::new();
    let t = o.or_else(|| { name = format!("em"); Some(b.cmd(&name)) });
    (t, name)
}
fn g4(o: Option<Command>) -> (Option<Command>, String) {
    let mut name = String::new();
    let t = o.or_else(|| { name = format!("em"); Some(Command::new(&name)) });
    (t, name)
}
fn h4(o: Option<usize>) -> (Option<usize>, String) {
    let mut name = String::new();
    let t = o.or_else(|| { name = format!("em"); Some(name.len()) });
    (t, name)
}
fn main4() { println!("{} {} {}", f2(&B { t: None }, None).1, g4(None).1, h4(None).1); }

fn main() {
    main2();
    main3();
    main4();
}
