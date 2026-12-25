struct Text<'a>(&'a str);

impl<'a> From<&'a String> for Text<'a> {
    fn from(s: &'a String) -> Self {
        Text(s)
    }
}

struct Printer<'c> {
    out: &'c mut String,
}

impl<'c> Printer<'c> {
    fn add<'t>(&mut self, text: impl Into<Text<'t>>) {
        self.out.push_str(text.into().0);
    }

    fn run(&mut self) {
        for i in 0..3 {
            let text = i.to_string();
            self.add(&text);
        }
    }
}

use std::sync::{Arc, Mutex};

fn take(shared: Arc<Mutex<Vec<u32>>>) -> Vec<u32> {
    match Arc::try_unwrap(shared) {
        Ok(owned) => owned.into_inner().unwrap(),
        Err(shared) => shared.lock().unwrap().clone(),
    }
}

use std::borrow::Borrow;
use std::collections::HashMap;

#[derive(PartialEq, Eq, Hash)]
struct Name(Vec<u8>);

impl Borrow<[u8]> for Name {
    fn borrow(&self) -> &[u8] {
        &self.0
    }
}

fn find<'a>(map: &'a HashMap<Name, u32>, name: &[u8]) -> Option<&'a u32> {
    let key = Name(name.to_vec());
    if let Some(value) = map.get(&key) {
        return Some(value);
    }
    None
}

struct Checker<'a> {
    list: &'a [u32],
    count: usize,
}

impl<'a> Checker<'a> {
    fn nodes(&self) -> &'a [u32] {
        self.list
    }

    fn run(&mut self, on: Option<()>) -> usize {
        let nodes = on.map(|_| self.nodes());
        self.count += 1;
        self.count + nodes.map_or(0, |nodes| nodes.len())
    }
}

fn main() {
    let mut out = String::new();
    Printer { out: &mut out }.run();
    println!("{out}");

    let shared = Arc::new(Mutex::new(vec![1]));
    println!("{:?}", take(Arc::clone(&shared)));

    let map = HashMap::from([(Name(b"a".to_vec()), 1)]);
    println!("{:?}", find(&map, b"a"));

    println!(
        "{}",
        Checker {
            list: &[1, 2],
            count: 0
        }
        .run(Some(()))
    );
}
