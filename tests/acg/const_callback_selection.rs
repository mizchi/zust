trait Math {
    const ADD: fn(u16) -> u16;
}
trait Other {
    const ADD: fn(u16) -> u16;
}
struct Number;
impl Math for Number {
    const ADD: fn(u16) -> u16 = |n| n + 1;
}
impl Other for Number {
    const ADD: fn(u16) -> u16 = |n| n + 2;
}
struct Select<const N: usize>;
impl<const N: usize> Select<N> {
    const CHOICE: fn() -> u32 = if N == 3 { || 12 } else { || 42 };
}
fn main() {
    assert_eq!(VALUE, 9);
    assert_eq!(ELEMENT, 12);
    let pair = (String::from("a"), String::from("b"));
    let take = || {
        let first = pair.0;
        let second = pair.1;
        first + &second
    };
    assert_eq!(take(), "ab");
    assert_eq!(<Number as Math>::ADD(2), 3);
    assert_eq!(<Number as Other>::ADD(2), 4);
    assert_eq!(Select::<3>::CHOICE(), 12);
    assert_eq!(Select::<4>::CHOICE(), 42);
    assert_eq!([(); usize::MAX].len(), usize::MAX);
    assert!(![(); usize::MAX].is_empty());
}

const fn update(mut n: u32) -> u32 {
    {
        let mut local = n;
        local += 4;
        n = local;
    }
    n
}

static VALUE: u32 = update(5);
static ELEMENT: u32 = {
    let a = &mut [2u32, 4];
    a[1] += 6;
    a[1] + a[0]
};
