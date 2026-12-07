fn main() {
    let mut value = 1;
    let reference = loop {
        let _unreached: () = break &value;
    };
    value = 2;
    println!("{reference}");
}
