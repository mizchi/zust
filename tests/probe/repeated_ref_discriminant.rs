const VALUE: isize = 21;
const LEN: usize = 4;
const INDEX: usize = 2;

enum Number {
    Repeated = *[&VALUE; LEN][INDEX],
    Literal = *[&30; 3][1],
}

#[repr(u8)]
enum Small {
    Repeated = *[&255; 3][2],
}

fn main() {
    assert_eq!(Number::Repeated as isize, 21);
    assert_eq!(Number::Literal as isize, 30);
    assert_eq!(Small::Repeated as u8, 255);
}
