// `std::env::home_dir()` (the home crate's unix `home_dir_inner`): $HOME when it is set and not empty, else the
// user's passwd entry
use std::path::PathBuf;

#[allow(deprecated)]
fn home() -> Option<PathBuf> {
    std::env::home_dir()
}

fn main() {
    let from_var = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from);
    println!("{}", from_var.is_none() || home() == from_var);
    unsafe { std::env::set_var("HOME", "/tmp/somewhere") };
    println!("{:?}", home());
    #[allow(deprecated)]
    let joined = std::env::home_dir().map(|p| p.join(".config"));
    println!("{:?}", joined);
    unsafe { std::env::set_var("HOME", "") };
    let fallback = home();
    // (no passwd entry is no home: None either way)
    println!("{}", fallback.map_or(true, |p| p.is_absolute()));
}
