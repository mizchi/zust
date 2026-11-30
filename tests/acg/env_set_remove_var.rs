// #265: env::set_var / env::remove_var (openssl-probe's init_ssl_cert_env_vars), libc's setenv / unsetenv
use std::env;
fn main() {
    unsafe { env::set_var("ZUST_T_A", "1"); }
    println!("{:?}", env::var("ZUST_T_A"));
    unsafe { env::set_var("ZUST_T_A", String::from("two")); }
    println!("{:?}", env::var("ZUST_T_A").ok());
    unsafe { env::remove_var("ZUST_T_A"); }
    println!("{:?}", env::var("ZUST_T_A").is_err());
}
