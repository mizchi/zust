fn check_if_let() {
    let first = String::from("first");
    let second = String::from("second");
    if let (Some(keep), Some(_)) = (Some(first.as_str()), Some(second.as_str())) {
        drop(second);
        println!("{keep}");
    }
}

fn check_match() {
    let first = String::from("unused");
    let second = String::from("second");
    match (Some(first.as_str()), Some(second.as_str())) {
        (None, _) => panic!(),
        (Some(_), Some(keep)) => {
            drop(first);
            println!("{keep}");
        }
        _ => panic!(),
    }
}

fn main() {
    check_if_let();
    check_match();
}
