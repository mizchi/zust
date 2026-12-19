use yoke::Yokeable;

#[derive(yoke_derive::Yokeable)]
struct Entry<'data> {
    label: &'data str,
}

fn main() {
    let entry = Entry { label: "yoke" };
    assert_eq!(entry.transform().label, "yoke");
}
