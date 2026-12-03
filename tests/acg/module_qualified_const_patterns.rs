mod numbers {
    pub mod nested {
        pub const SEVEN: i64 = 7;
        pub const UNIT: () = ();
    }
}

const WIDTH: usize = numbers::nested::SEVEN as usize;

fn classify(pair: (i32, i64)) -> i32 {
    match pair {
        (0, self::numbers::nested::SEVEN) => 1,
        _ => 2,
    }
}

fn main() {
    let _: [u8; WIDTH] = [0; 7];
    assert_eq!(classify((0, 7)), 1);
    assert_eq!(classify((0, 0)), 2);
    assert_eq!(match (0, 7) {
        (0, self::numbers::nested::SEVEN) => 1,
        _ => 2,
    }, 1);
    assert!(matches!((), crate::numbers::nested::UNIT));
}
