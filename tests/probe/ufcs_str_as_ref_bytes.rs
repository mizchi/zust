fn main() {
    let s: &str = "hi";
    let b = <str as AsRef<[u8]>>::as_ref(s)[0];
    println!("{}", b);
    println!("{}", <str as core::convert::AsRef<str>>::as_ref(s));
    let text = String::from("world");
    println!("{}", <str as AsRef<[u8]>>::as_ref(&text)[1]);
}
