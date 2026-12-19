use zerofrom::ZeroFrom;

#[derive(zerofrom_derive::ZeroFrom)]
struct Entry<'data> {
    #[zerofrom(clone)]
    label: &'data str,
}

fn main() {
    let text = String::from("value");
    let source = Entry {
        label: text.as_str(),
    };
    let result = Entry::zero_from(&source);
    assert_eq!(result.label, "value");
    assert!(result.label.as_ptr() == source.label.as_ptr());
}
