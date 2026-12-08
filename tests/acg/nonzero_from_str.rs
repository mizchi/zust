use std::num::{IntErrorKind, NonZeroI128, NonZeroI32, NonZeroU8, NonZeroUsize};
use std::str::FromStr;

fn parse_unsigned(input: &str) -> Result<NonZeroU8, ()> {
    input.parse().map_err(|_| ())
}

fn main() {
    let signed = "-2147483648".parse::<NonZeroI32>().unwrap();
    let wide = NonZeroI128::from_str("-170141183460469231731687303715884105728").unwrap();
    let pointer_sized: NonZeroUsize = "42".parse().unwrap();
    println!("{} {} {}", signed.get(), wide.get(), pointer_sized.get());
    println!("{:?} {:?}", parse_unsigned("+255"), parse_unsigned("0"));
    for (input, kind) in [
        ("0", IntErrorKind::Zero),
        ("", IntErrorKind::Empty),
        ("256", IntErrorKind::PosOverflow),
        ("-1", IntErrorKind::InvalidDigit),
    ] {
        let error = input.parse::<NonZeroU8>().unwrap_err();
        assert_eq!(error.kind(), &kind);
    }
    let error = "-2147483649".parse::<NonZeroI32>().unwrap_err();
    assert_eq!(error.kind(), &IntErrorKind::NegOverflow);
}
