// `&flag` with `flag: &String` where a `&str` is expected: the String's own `as_str`, not the method of a trait out of
// scope that an impl gives String (rustix's `Arg::as_str`, beside rusty-fork's `env_var_for_flag(&flag)`)
mod rx {
    pub trait Arg {
        fn as_str(&self) -> Result<&str, ()>;
    }
    impl Arg for String {
        fn as_str(&self) -> Result<&str, ()> {
            Err(())
        }
    }
    impl Arg for &String {
        fn as_str(&self) -> Result<&str, ()> {
            Err(())
        }
    }
}

fn var_for(flag: &str) -> String {
    let mut v = "VAR_".to_owned();
    v.push_str(&flag.to_uppercase());
    v
}

enum E {
    Unknown(String),
}

fn show(e: &E) -> String {
    match *e {
        E::Unknown(ref flag) => {
            let f = |_: &E| format!("{:?} {}", flag, var_for(&flag));
            f(e)
        }
    }
}

fn main() {
    println!("{}", show(&E::Unknown("abc".to_string())));
    let s = String::from("x");
    let r = &s;
    println!("{} {}", var_for(&r), var_for(r));
    use rx::Arg;
    println!("{:?}", Arg::as_str(r));
}
