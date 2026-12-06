trait Other { type Output; fn other(&self) -> Self::Output; }
trait Make<K> { type Output; fn make(self, key: K) -> Self::Output; }
struct Work;
impl Other for Work { type Output = u16; fn other(&self) -> u16 { 1 } }
impl Make<u8> for Work { type Output = u64; fn make(self, key: u8) -> u64 { (1u64 << 40) + key as u64 } }
impl Make<u32> for Work { type Output = u32; fn make(self, key: u32) -> u32 { key + 8 } }
fn make<F, K>(value: F, key: K) -> Option<F::Output>
where F: Make<K> {
    Some(<F as Make<K>>::make(value, key))
}
fn main() {
    let a: Option<u64> = make(Work, 2u8);
    let b: Option<u32> = make(Work, 3u32);
    println!("{} {} {}", a.unwrap(), b.unwrap(), Work.other());
}
