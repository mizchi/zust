mod numbers {
    pub mod nested {
        #[allow(non_upper_case_globals)]
        pub const seven: i64 = 7;
        pub const UNIT: () = ();
    }
}

const WIDTH: usize = numbers::nested::seven as usize;

fn classify(pair: (i32, i64), seven: i32) -> i32 {
    match pair {
        (0, self::numbers::nested::seven) => 1,
        _ => seven,
    }
}

fn main() {
    let _: [u8; WIDTH] = [0; 7];
    assert_eq!(classify((0, 7), 2), 1);
    assert_eq!(classify((0, 0), 2), 2);
    assert_eq!(match (0, 7) {
        (0, self::numbers::nested::seven) => 1,
        _ => 2,
    }, 1);
    assert!(matches!((), crate::numbers::nested::UNIT));
}
