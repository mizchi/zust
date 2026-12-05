// std::env::VarError: `NotUnicode(OsString)` is a tuple variant (tokio's loom/std matches it), Clone / PartialEq /
// Debug, and its Display
use std::env::{self, VarError};
fn classify(r: Result<String, VarError>) -> &'static str {
    match r {
        Ok(_) => "set",
        Err(VarError::NotPresent) => "absent",
        Err(VarError::NotUnicode(_)) => "not unicode",
    }
}
fn main() {
    let r = env::var("ZUST_SURELY_UNSET_VARIABLE_7319");
    println!("{}", classify(r.clone()));
    let e = r.unwrap_err();
    println!("{} {:?} {}", e, e, e == VarError::NotPresent);
}
