use std::collections::{BTreeMap, HashMap};
fn main() {
    let mut m: HashMap<String, u32> = HashMap::new();
    m.insert("a".into(), 1);
    println!("{:?}", m.get_key_value("a"));
    let mut b: BTreeMap<String, u32> = BTreeMap::new();
    b.insert("a".into(), 1);
    println!("{:?}", b.get_key_value("a"));
    let s: &[u8] = b" ab ";
    println!(
        "{:?} {:?} {:?}",
        s.trim_ascii(),
        s.trim_ascii_start(),
        s.trim_ascii_end()
    );
    let t = " ab ";
    println!(
        "{:?} {:?} {:?}",
        t.trim_ascii(),
        t.trim_ascii_start(),
        t.trim_ascii_end()
    );
    println!(
        "{} {}",
        "héllo".floor_char_boundary(2),
        "héllo".ceil_char_boundary(2)
    );
    let mut o = Some(3);
    println!("{:?}", o.take_if(|x| *x > 2));

    let s = "\u{2000} x \u{b}";
    println!(
        "{:?} {} {}",
        s.trim_ascii(),
        s.ceil_char_boundary(99),
        s.floor_char_boundary(1)
    );
    let mut o = Some(1);
    let r = o.take_if(|n| {
        *n += 1;
        false
    });
    println!("{r:?} {o:?}");
}
