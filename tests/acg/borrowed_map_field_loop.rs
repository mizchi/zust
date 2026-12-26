use std::collections::HashMap;
struct Types {
    info: HashMap<usize, u32>,
    count: usize,
}

impl Types {
    fn update(&mut self) {
        let mut merged = HashMap::new();
        for (&id, &value) in &self.info {
            merged.insert(id, value + 2);
        }
        for (&id, value) in &mut self.info {
            self.count += 1;
            if let Some(&new) = merged.get(&id) {
                *value = new;
            }
        }
    }
}

fn main() {
    let mut info = HashMap::new();
    info.insert(1, 3);
    let mut types = Types { info, count: 0 };
    types.update();
    println!("{}", types.info[&1]);
}
