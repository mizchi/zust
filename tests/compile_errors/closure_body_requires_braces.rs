fn main() {
    let _ = Some(1u8).map(|v|
        println!("{v}");
        v
    );
}
