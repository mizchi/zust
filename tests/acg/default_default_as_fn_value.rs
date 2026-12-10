fn main() {
    let a: Option<Vec<u32>> = None;
    let v = a.unwrap_or_else(Default::default);
    let mut o: Option<Vec<u32>> = None;
    o.get_or_insert_with(Default::default).push(3);
    let mut b: Option<Box<Vec<u32>>> = None;
    b.get_or_insert_with(Default::default).push(4);
    let s: String = Option::<String>::None.unwrap_or_else(Default::default);
    println!("{:?} {:?} {:?} {:?}", v, o, b, s);
}
