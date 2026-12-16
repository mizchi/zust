use time_macros::{date, time};

fn main() {
    let day = date!(2024 - 02 - 29);
    let hour = time!(21:08:05);
    assert_eq!(day.day(), 29);
    assert_eq!(hour.hour(), 21);
}
