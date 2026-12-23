// The value of a `match` borrows what the arm's binding owns, and is stored but not read (rustc's E0597)
fn main() {
    let mut args = std::env::args_os();
    let _arg = match args.next() {
        Some(arg) => match arg.to_str() {
            Some(arg) => arg,
            None => return,
        },
        None => return,
    };
}
