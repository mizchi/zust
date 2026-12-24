#[derive(Debug, PartialEq)]
#[repr(i128)]
enum Wide {
    Low(Box<u64>) = 3,
    High(usize) = (1i128 << 88) + 3,
    Negative = -(1i128 << 74) + 3,
}

#[repr(u128)]
enum Unsigned {
    First = 0xffff_ffff_ffff_ffff,
    Middle = (1u128 << 127) - 1,
    Boundary,
    Next,
}

fn read(value: &Wide) -> usize {
    match value {
        Wide::High(n) => *n,
        Wide::Low(n) => **n as usize,
        Wide::Negative => 7,
    }
}

fn main() {
    let low = Wide::Low(Box::new(11));
    let high = Wide::High(13);
    assert_ne!(low, high);
    assert_eq!(high, Wide::High(13));
    assert_ne!(high, Wide::Negative);
    println!("{} {} {}", read(&low), read(&high), read(&Wide::Negative));
    println!("{:?} {:?} {:?}", low, high, Wide::Negative);
    assert_eq!(Unsigned::First as u128, u64::MAX as u128);
    assert_eq!(Unsigned::Middle as u128, i128::MAX as u128);
    assert_eq!(Unsigned::Next as u128, (1u128 << 127) + 1);
    assert_eq!(Unsigned::Boundary as u128, 1u128 << 127);
}
