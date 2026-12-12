struct Ranged<const MIN: i32, const MAX: i32>(i32);

impl<const MIN: i32, const MAX: i32> Ranged<MIN, MAX> {
    const fn new(value: i32) -> Option<Self> {
        if MIN <= value && value <= MAX { Some(Self(value)) } else { None }
    }
}

const MIN: i32 = -99;
const MAX: i32 = 99;
type Years = Ranged<MIN, MAX>;

struct Wide<const VALUE: u128>;

impl<const VALUE: u128> Wide<VALUE> {
    fn get(self) -> u128 { VALUE }
}

const TOP: u128 = u128::MAX;
type MaxWide = Wide<TOP>;

macro_rules! ranged {
    ($ty:ty: $value:ident) => {
        match <$ty>::new($value) {
            Some(value) => value,
            None => return None,
        }
    };
}

const fn year(input: i32) -> Option<Years> { Some(ranged!(Years: input)) }

fn main() {
    assert_eq!(year(-3).unwrap().0, -3);
    assert!(year(123).is_none());
    let value: MaxWide = Wide::<TOP>;
    assert_eq!(value.get(), u128::MAX);
}
