// std's `dyn ToString` objects: in a slice, a struct's field, behind `&`, `Box<.. + Send>` and `Rc<dyn
// std::string::ToString>`, of std's types and a program's Display. ToString has a blanket impl for every
// Display type, so the object calls Display's fmt
use std::fmt;
use std::rc::Rc;

struct P(i32, i32);

impl fmt::Display for P {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "({}, {})", self.0, self.1)
    }
}

struct List {
    list: Vec<Box<dyn ToString + 'static>>,
}

fn show(v: &[Box<dyn ToString>]) -> String {
    v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
}

fn label(x: &dyn ToString) -> String {
    format!("<{}>", x.to_string())
}

fn boxed(n: i32) -> Box<dyn ToString + Send> {
    if n > 0 { Box::new(n) } else { Box::new("neg") }
}

fn main() {
    let v: Vec<Box<dyn ToString>> = vec![Box::new(1), Box::new("a"), Box::new(P(3, 4))];
    println!("{}", show(&v));
    let mut l = List { list: Vec::new() };
    l.list.push(Box::new(5));
    l.list.push(Box::new('x'));
    println!("{} {}", l.list[0].to_string(), l.list[1].to_string());
    let items: Vec<&dyn ToString> = vec![&1u8, &'c', &P(1, 2), &"s"];
    for i in &items {
        print!("{} ", label(*i));
    }
    println!();
    println!("{} {}", boxed(3).to_string(), boxed(-1).to_string());
    let s: Rc<dyn std::string::ToString> = Rc::new(2.5f64);
    println!("{}", s.to_string().len());
}
