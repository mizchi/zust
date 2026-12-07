use std::env;

fn main() {
    unsafe { env::set_var("ZUST_VAR_OS_TO_STR", "worker"); }
    let value = env::var_os("ZUST_VAR_OS_TO_STR").unwrap();
    println!("{}", value.to_str().unwrap());
}
