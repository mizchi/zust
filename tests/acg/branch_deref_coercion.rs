// Branches of a match / if / if-let that give a `&String`, `&Arc<str>`, `&Box<str>` or `&Vec<T>` beside a `&str` /
// `&[T]` meet at the unsized one, as rustc's deref coercion of the earlier branch to the later one's type (cc's
// `match &self.name { Some(n) => n, None => "unknown" }`)
use std::sync::Arc;

fn name(o: &Option<String>) -> usize {
    let n = match o {
        Some(n) => n,
        None => "anon",
    };
    n.len()
}

fn label(o: &Option<Arc<str>>) -> String {
    let s = match o {
        None => "none",
        Some(a) => a,
    };
    s.to_uppercase()
}

fn pick(flag: bool, owned: &String, boxed: &Box<str>) -> String {
    let a = if flag { owned } else { "lit" };
    let b = if flag { "lit" } else { boxed };
    format!("{a}-{b}")
}

fn first(v: &Option<Vec<u8>>) -> usize {
    let s = if let Some(v) = v { v } else { &[1u8, 2][..] };
    s.len()
}

fn main() {
    println!("{} {}", name(&Some("alice".to_string())), name(&None));
    println!("{} {}", label(&Some(Arc::from("arc"))), label(&None));
    let owned = String::from("own");
    let boxed: Box<str> = "box".into();
    println!("{} {}", pick(true, &owned, &boxed), pick(false, &owned, &boxed));
    println!("{} {}", first(&Some(vec![1, 2, 3])), first(&None));
}
