// A number's `into()` whose target a later use decides (miniz_oxide's `let symbol = self.fast_lookup(b).into();`
// returned as an i32, and `let n = l.num_extra.into();` passed as a u32)
struct T { fast: [i16; 4] }
impl T {
    fn fast_lookup(&self, b: u64) -> i16 { self.fast[(b & 3) as usize] }
    fn tree_lookup(&self, s: i32, _b: u64) -> (i32, u32) { (s - 1, 0) }
    fn lookup(&self, bit_buf: u64) -> (i32, u32) {
        let symbol = self.fast_lookup(bit_buf).into();
        if symbol >= 0 {
            let length = (symbol >> 9) as u32;
            (symbol, length)
        } else {
            self.tree_lookup(symbol, bit_buf)
        }
    }
}
fn main() {
    let t = T { fast: [1024, -5, 3, 0] };
    println!("{:?} {:?}", t.lookup(0), t.lookup(1));
    println!("{}", extra(&L { num_extra: 4 }));
    println!("{} {}", initial_id(true).unwrap().0, initial_id(false).unwrap().0);
}
struct L { num_extra: u8 }
fn read_bits(n: u32) -> u32 { n * 3 }
#[allow(dead_code)]
fn extra(l: &L) -> u32 {
    let num_extra = l.num_extra.into();
    read_bits(num_extra)
}

struct StreamId(u32);
impl From<u32> for StreamId {
    fn from(value: u32) -> Self { Self(value) }
}

fn initial_id(server: bool) -> Result<StreamId, ()> {
    let next = if server { 1 } else { 2 };
    Ok(next.into())
}
