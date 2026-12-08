struct Entry {
    default_entry: Option<&'static str>,
}

impl Entry {
    fn name(&self) -> &str {
        self.default_entry.as_deref().unwrap_or("default")
    }
}

fn shared<'a, T: ?Sized>(option: &'a Option<&T>) -> Option<&'a T> {
    option.as_deref()
}

fn main() {
    let entry = Entry { default_entry: Some("main") };
    let missing = Entry { default_entry: None };
    let bytes: &[u8] = &[7, 9];
    let number = 42u32;
    println!("{} {}", entry.name(), missing.name());
    println!("{:?} {:?}", shared(&Some(bytes)), shared(&Some(&number)));
}
