fn main() {
    let make = {
        let local = String::from("expired");
        let state = (local.as_str(), String::from("other"));
        move || state.0
    };
    println!("{}", make());
}
