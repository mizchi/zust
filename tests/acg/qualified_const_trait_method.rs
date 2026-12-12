trait Split<I, O, const WIDTH: usize, const COUNT: usize> {
    fn map(self, f: impl Fn([I; WIDTH]) -> O) -> [O; COUNT];
}

impl<I, O> Split<I, O, 1, 2> for [I; 2] {
    fn map(self, f: impl Fn([I; 1]) -> O) -> [O; 2] {
        let [a, b] = self;
        [f([a]), f([b])]
    }
}

impl<I, O> Split<I, O, 2, 1> for [I; 2] {
    fn map(self, f: impl Fn([I; 2]) -> O) -> [O; 1] {
        [f(self)]
    }
}

trait Fill<const N: usize, T: Copy> {
    fn fill(value: T) -> [T; N] {
        [value; N]
    }
}

struct Marker;
impl<const N: usize, T: Copy> Fill<N, T> for Marker {}

fn fill_for_length<const N: usize>() -> [u8; N] {
    <Marker as Fill<N, u8>>::fill(7)
}

trait Check<const N: u8> {
    fn run() -> u8 { 9 }
}

impl Check<0> for Marker {}

fn check_with_bound<const N: u8>() -> u8
where
    Marker: Check<N>,
{
    <Marker as Check<N>>::run()
}

fn main() {
    let narrow = <[u8; 2] as Split<u8, u8, 1, 2>>::map([1, 2], |row| row[0]);
    let wide = <[u8; 2] as Split<u8, u8, 2, 1>>::map([1, 2], |row| row[0] + row[1]);
    assert_eq!(narrow, [1, 2]);
    assert_eq!(wide, [3]);

    let values = <Marker as Fill<3, u8>>::fill(7);
    assert_eq!(values, [7, 7, 7]);
    assert_eq!(fill_for_length::<2>(), [7, 7]);
    assert_eq!(check_with_bound::<0>(), 9);
}
