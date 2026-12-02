// std's free fns brought in by name, `use std::fs::{read_link, read_to_string};` / `use std::env::var;`, called bare
// (iana-time-zone's tz_linux.rs), `read_link`'s PathBuf into a String, and `String::replace_range` of any range
use std::env::var;
use std::fs::{read_link, read_to_string};
fn main() {
    let missing = read_to_string("/nonexistent/zust-test").is_err();
    let link = read_link("/nonexistent/zust-link").map(|p| p.into_os_string().into_string().unwrap_or_default());
    println!("{} {} {}", missing, link.is_err(), var("ZUST_TEST_SURELY_UNSET").is_err());
    let mut s = String::from("/usr/share/zoneinfo/Europe/Berlin");
    let prefix = "/usr/share/zoneinfo/";
    if s.starts_with(prefix) {
        s.replace_range(..prefix.len(), "");
    }
    let mut t = String::from("hello world");
    t.replace_range(0..5, "HEY");
    t.replace_range(4.., "!");
    let mut u = String::from("abc");
    u.replace_range(1..=1, "XYZ");
    println!("{} {} {}", s, t, u);
}
