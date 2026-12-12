trait Split<I, O, const WIDTH: usize, const COUNT: usize> {
    fn split_map(self, f: impl Fn([I; WIDTH]) -> O) -> [O; COUNT];
}

impl<I, O> Split<I, O, 1, 3> for [I; 3] {
    fn split_map(self, f: impl Fn([I; 1]) -> O) -> [O; 3] {
        let [a, b, c] = self;
        [f([a]), f([b]), f([c])]
    }
}

impl<I, O> Split<I, O, 1, 2> for [I; 2] {
    fn split_map(self, f: impl Fn([I; 1]) -> O) -> [O; 2] {
        let [a, b] = self;
        [f([a]), f([b])]
    }
}

impl<I, O> Split<I, O, 2, 1> for [I; 2] {
    fn split_map(self, f: impl Fn([I; 2]) -> O) -> [O; 1] {
        [f(self)]
    }
}

fn first(row: [u8; 1]) -> u8 {
    row[0]
}

fn sum(row: [u8; 2]) -> u8 {
    row[0] + row[1]
}

fn main() {
    let narrow = [1u8, 2].split_map(first);
    let wide = [1u8, 2].split_map(sum);
    let closure = [1u8, 2].split_map(|row: [u8; 2]| row[0] + row[1]);
    let primitive = [1u8, 2].split_map(u16::from_be_bytes);
    let untyped: [u8; 2] = [1u8, 2].split_map(|row| row[0]);
    assert_eq!(narrow, [1, 2]);
    assert_eq!(wide, [3]);
    assert_eq!(closure, [3]);
    assert_eq!(primitive, [258]);
    assert_eq!(untyped, [1, 2]);
    assert_eq!([1u8, 2, 3].split_map(first), [1, 2, 3]);
}
