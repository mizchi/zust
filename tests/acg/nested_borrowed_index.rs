use std::ops::Index;

struct Map<T>(T);

impl<T> Index<&str> for Map<T> {
    type Output = T;
    fn index(&self, _: &str) -> &T {
        &self.0
    }
}

impl<T> Index<usize> for Map<T> {
    type Output = usize;
    fn index(&self, _: usize) -> &usize {
        &42
    }
}

struct Name<'a> {
    name: &'a str,
}

struct Table {
    map: Map<Map<(u32, Vec<u32>)>>,
}

impl Table {
    fn get(&self, key: &Name) -> u32 {
        self.map["outer"][key.name].0
    }
}

fn main() {
    let table = Table { map: Map(Map((7, vec![]))) };
    println!("{}", table.get(&Name { name: "a" }));
    println!("{}", table.map[0]);
}
