struct Compact(String);
impl Compact {
    fn into_string(self) -> String {
        self.0
    }
}
impl FromIterator<Compact> for String {
    fn from_iter<T: IntoIterator<Item = Compact>>(iter: T) -> Self {
        let mut it = iter.into_iter();
        match it.next() {
            None => String::new(),
            Some(buf) => buf.into_string(),
        }
    }
}
fn format_radix(mut x: u32, radix: u32) -> String {
    debug_assert!((2..=36).contains(&radix));
    let mut result = vec![];
    loop {
        let m = x % radix;
        x /= radix;
        result.push(std::char::from_digit(m, radix).unwrap());
        if x == 0 {
            break;
        }
    }
    result.into_iter().rev().collect()
}
struct Extra(String);
impl Extra {
    fn into_string(self) -> String {
        self.0
    }
}
impl FromIterator<Extra> for String {
    fn from_iter<T: IntoIterator<Item = Extra>>(iter: T) -> Self {
        let mut it = iter.into_iter();
        match it.next() {
            None => String::new(),
            Some(buf) => buf.into_string(),
        }
    }
}
fn main() {
    println!("{}", format_radix(255, 16));
    let s: String = ["abc", "def"].into_iter().collect();
    let v: String = vec![String::from("a"), String::from("b")]
        .into_iter()
        .collect();
    let local: String = [Compact(String::from("local"))].into_iter().collect();
    let other = String::from_iter([Extra(String::from("other"))]);
    println!(
        "{} {} {} {} {}",
        s,
        v,
        local,
        other,
        String::from_iter(['x', 'y'])
    );
}
