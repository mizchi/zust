struct Mark(u8);

impl Drop for Mark {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}

fn insert(present: Option<usize>, mark: Mark) {
    let mut groups = Vec::new();
    let index = present.unwrap_or_else(|| {
        groups.push(vec![mark]);
        groups.len() - 1
    });
    println!("{} {}", index, groups.len());
}

fn main() {
    insert(None, Mark(1));
    insert(Some(3), Mark(2));
    let item = String::from("field");
    let nested = (|| vec![(2, Some(item))])();
    println!("{:?}", nested);

    let name = String::from("kept");
    let clones = || vec![name.clone()];
    let refs = || vec![&name];
    println!("{:?} {:?} {:?} {:?}", clones(), clones(), refs(), refs());
    let repeat = || vec![name; 2];
    println!("{:?}", repeat());
}
