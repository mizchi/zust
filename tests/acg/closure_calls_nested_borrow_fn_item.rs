struct Metadata<'a> {
    text: &'a str,
}

fn visit(mut visitor: impl FnMut(Metadata)) {
    visitor(Metadata { text: "nested" });
}

fn run<F: Fn(&Metadata)>(read: F) {
    visit(|metadata| read(&metadata));
}

fn print(metadata: &Metadata) {
    println!("{}", metadata.text);
}

fn main() {
    run(print);
}
