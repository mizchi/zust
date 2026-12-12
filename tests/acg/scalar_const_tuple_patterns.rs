const fn parts(year: i32) -> (i32, u16) {
    (year, 1)
}

const fn marker(input: char) -> (char, u8) {
    (input, 0)
}

const fn days(input: i32) -> i32 {
    let (year, _): (i32, u8) = (input, 0);
    let extra = {
        let (year, day) = parts(year + 1);
        year + day as i32
    };
    let (year, day) = parts(year);
    let (check, _) = marker('€');
    year * 365 + day as i32 + extra + check as i32 - 8364
}

struct Span<const N: i32>;
type Days = Span<{ days(-10) }>;
struct Calendar(Days);

const fn table() -> [i32; 2] {
    let (year, day) = parts(2026);
    let table = [year, day as i32];
    table
}

static TABLE: [i32; 2] = table();

fn main() {
    let _: Calendar = Calendar(Span::<-3657>);
    assert_eq!(TABLE, [2026, 1]);
}
