struct Item(u32);
impl Drop for Item {
    fn drop(&mut self) {
        println!("drop {}", self.0);
    }
}
fn data_len(bytes: &[u8]) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(bytes.get(8..16)?.try_into().ok()?)).ok()
}

fn main() {
    let bytes: &[u8] = &[1, 2, 3, 4];
    println!(
        "{} {:?}",
        u32::from_be_bytes(bytes.try_into().ok().unwrap()),
        data_len(bytes)
    );
    let mut data = [0u8; 16];
    data[8] = 42;
    println!("{:?}", data_len(&data));

    let mut v = vec![(1u32, String::from("one")), (2, String::from("two"))];
    let mut w = Vec::new();
    let source = 1;
    let size = 1;
    for (at, name) in v.extract_if(.., |(at, _)| (source..source + size).contains(at)) {
        w.push((at - source, name));
    }
    println!("{v:?} {w:?}");

    let mut a = vec![0, 1, 2, 3, 4, 5];
    let mut called = 0;
    {
        let mut iter = a.extract_if(1..5, |x| {
            called += 1;
            *x += 10;
            *x % 2 == 0
        });
        println!("{:?}", iter.next());
    }
    println!("{called} {a:?}");
    drop(a.extract_if(.., |_| true));
    let extracted: Vec<_> = a.extract_if(1..=3, |i| *i % 2 == 1).collect();
    println!("{extracted:?} {a:?}");

    let mut items = vec![Item(0), Item(1), Item(2), Item(3)];
    for item in items.extract_if(.., |x| x.0 % 2 == 0) {
        println!("take {}", item.0);
    }
    println!("left {}", items.len());
}
