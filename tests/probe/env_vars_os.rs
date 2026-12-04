use std::env::{var_os as get, vars_os as snapshot, VarsOs};

mod env {
    pub fn var_os() -> u32 { 43 }
}

fn main() {
    let key = "ZUST_TEST_ENV_VARS_OS";
    unsafe { std::env::set_var(key, "before=after"); }
    let before: VarsOs = snapshot();
    assert_eq!(get(key).unwrap(), "before=after");
    assert_eq!(env::var_os(), 43);

    unsafe { std::env::set_var(key, ""); }
    assert_eq!(std::env::var_os(key).unwrap(), "");
    let mut found = false;
    for (name, value) in before {
        if name == key {
            assert_eq!(value, "before=after");
            found = true;
        }
    }
    assert!(found);
    unsafe { std::env::remove_var(key); }
    assert!(get(key).is_none());
}
