use zerovec::ZeroVec;

#[zerovec_derive::make_ule(DateUle)]
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Date {
    year: u16,
    month: u8,
}

fn main() {
    let dates: ZeroVec<Date> = ZeroVec::alloc_from_slice(&[Date {
        year: 2024,
        month: 2,
    }]);
    let first = dates.get(0).unwrap();
    assert_eq!((first.year, first.month), (2024, 2));
}
