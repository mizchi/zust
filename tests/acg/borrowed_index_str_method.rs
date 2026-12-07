use std::ops::Index;

struct Captures<'a>(&'a str);

impl Index<&str> for Captures<'_> {
    type Output = str;

    fn index(&self, key: &str) -> &str {
        assert_eq!(key, "id");
        self.0
    }
}

fn main() {
    let captures = Captures("12");
    let id = captures["id"].to_string();
    println!("{} {}", id, captures["id"].len());
}
