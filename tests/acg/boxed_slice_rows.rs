#[derive(Clone, Copy)]
enum Quant {
    One,
    Other,
}
impl From<u8> for Quant {
    fn from(v: u8) -> Self {
        if v == 0 { Self::One } else { Self::Other }
    }
}
struct Query {
    table: Box<[Box<[Quant]>]>,
}
fn build(n: u32) -> Query {
    let mut rows = Vec::with_capacity(n as usize);
    for i in 0..n {
        let mut values = Vec::with_capacity(n as usize);
        for j in 0..n {
            let value = (i + j) as u8;
            values.push(value.into());
        }
        rows.push(values.into());
    }
    Query { table: rows.into() }
}
fn main() {
    let q = build(3);
    println!(
        "{} {} {}",
        q.table.len(),
        q.table[1].len(),
        q.table[1][2] as u8
    );
}
