struct T { data: [u64; if Self::C { 0 } else { Self::N * 2 }] }
impl T {
    const C: bool = false;
    const N: usize = 3;
    const fn new() -> Self {
        let mut data = [0; if Self::C { 0 } else { Self::N * 2 }];
        data[5] = 9;
        T { data }
    }
}
fn main() {
    let t = T::new();
    println!("{:?}", t.data);

    let mut visits = 0u32;
    let _ = [{ visits += 1; 0u8 }; 4_000_000_000];
    let _ = [{ visits += 1; () }; 4_000_000_000];
    assert_eq!(visits, 2);
}
