trait Limit {
    const START: u16;
    const END: u16 = 5;
}

struct S;
impl Limit for S {
    const START: u16 = 2;
}

impl S {
    const LOW: u64 = 2;
}

fn main() {
    assert!(matches!(1, .. <S as Limit>::START));
    assert!(matches!(2, (..= <S as Limit>::START)));
    assert!(matches!(4, <S as Limit>::START .. <S as Limit>::END));
    assert!(!matches!(5, <S as Limit>::START .. <S as Limit>::END));
    assert!(matches!(5, <S as Limit>::START ..= <S as Limit>::END));
    assert!(matches!(2u64, <S>::LOW));

    let matched = match 1 {
        ..= <S>::LOW => true,
        _ => false,
    };
    assert!(matched);

    let mut matched = false;
    if let ..= <S as Limit>::START = 2 {
        matched = true;
    }
    assert!(matched);
}
