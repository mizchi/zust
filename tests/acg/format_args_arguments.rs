// `format_args!(..)`: an fmt::Arguments of the text, whose Debug is the text itself as std's (proc-macro2's
// `debug.field("lit", &format_args!("{}", self.repr))`), and a Display for `{}`, write_fmt and `.to_string()`
use std::fmt;
use std::fmt::Write;

struct Lit {
    repr: String,
}

impl fmt::Debug for Lit {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut d = f.debug_struct("Literal");
        d.field("lit", &format_args!("{}", self.repr));
        d.finish()
    }
}

fn log(args: fmt::Arguments) -> String {
    format!("[{}]", args)
}

fn main() {
    let l = Lit { repr: String::from("\"a\\\"b\"") };
    println!("{:?}", l);
    println!("{}", format_args!("{}-{}", 1, 2));
    println!("{:?}", format_args!("x{}", "y"));
    let mut s = String::new();
    s.write_fmt(format_args!("{:03}", 7)).unwrap();
    println!("{}", s);
    println!("{}", log(format_args!("{} {}", "a", 2)));
    println!("{}", format_args!("{}", 5).to_string());
}
