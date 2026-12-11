const fn checked(input: i32) -> i32 {
    let lower = input - 1;
    {
        debug_assert!(input > lower);
        let input = lower;
        assert!(input == lower);
        input + 2
    }
}

struct Span<const N: i32>;
type Checked = Span<{ checked(-10) }>;
struct Calendar(Checked);

fn main() {
    let _: Calendar = Calendar(Span::<-9>);
}
