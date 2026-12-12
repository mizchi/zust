use std::fmt;

struct Table;

impl Table {
    fn fmt(&mut self) -> u8 {
        1
    }
}

impl fmt::Display for Table {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("table")
    }
}

struct Item(Table);

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let table = &self.0;
        table.fmt(f)
    }
}

fn main() {
    println!("{}", Item(Table));

    // Display is outside this scope, so this call can use the inherent method.
    let mut table = Table;
    assert_eq!(table.fmt(), 1);

    // With Display in scope, the existing mutable reference still matches first.
    {
        use std::fmt::Display;
        let borrowed = &mut table;
        assert_eq!(borrowed.fmt(), 1);
    }
}
