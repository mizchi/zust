// flat_map / flatten of references to slices and arrays: std's `IntoIterator for &[T]` / `&[T; N]`, their slice
// iterator (bindgen's `fields.iter().flat_map(|field| match *field { Field::Bitfields(ref bu) => &*bu.bitfields, .. => &[] })`)
struct Bitfield {
    name: Option<String>,
}
struct Unit {
    bitfields: Vec<Bitfield>,
}
#[allow(dead_code)]
enum Field {
    Bitfields(Unit),
    DataMember(u8),
}
fn main() {
    let fields = vec![
        Field::DataMember(1),
        Field::Bitfields(Unit { bitfields: vec![Bitfield { name: Some("a".into()) }, Bitfield { name: None }, Bitfield { name: Some("b".into()) }] }),
    ];
    let names: Vec<&str> = fields
        .iter()
        .flat_map(|field| match *field {
            Field::Bitfields(ref bu) => &*bu.bitfields,
            Field::DataMember(_) => &[],
        })
        .filter_map(|b| b.name.as_deref())
        .collect();
    println!("{:?}", names);
    let s: &[u8] = &[1, 2];
    let v: Vec<u8> = (0..2).flat_map(|_| s).copied().collect();
    println!("{:?}", v);
    let w: Vec<Vec<u8>> = vec![vec![3], vec![4, 5]];
    let x: Vec<u8> = w.iter().flat_map(|v| &v[..]).copied().collect();
    let y: u32 = w.iter().map(|v| &v[..]).flatten().map(|&b| b as u32).sum();
    println!("{:?} {}", x, y);
    let pairs = [[1u16, 2], [3, 4]];
    let z: Vec<u16> = pairs.iter().flat_map(|p| p).map(|&e| e * 10).collect();
    println!("{:?}", z);
    let mut grid = vec![vec![1i32, 2], vec![3]];
    for e in grid.iter_mut().flat_map(|row| &mut row[..]) {
        *e = -*e;
    }
    println!("{:?}", grid);
}
