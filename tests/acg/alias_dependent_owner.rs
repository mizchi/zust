struct Input<R, O>(R, O);
struct Rows<R, P, O> { program: P, value: R, offset: O }

type Once<R, O> = Rows<R, Input<R, O>, O>;

trait Program<R, O> {}
impl<R, O> Program<R, O> for Input<R, O> {}

impl<R: Clone, P: Program<R, O>, O: Clone> Rows<R, P, O> {
    fn new(program: Input<R, O>) -> Once<R, O> {
        Rows { value: program.0.clone(), offset: program.1.clone(), program }
    }
}

impl<R: Clone, O: Clone> Input<R, O> {
    fn rows(self) -> Once<R, O> {
        Once::new(self)
    }
}

fn main() {
    let rows = Input(9u8, 10u16).rows();
    assert_eq!(rows.value, 9);
    assert_eq!(rows.offset, 10);
    let make: fn(Input<u8, u16>) -> Once<u8, u16> = Once::new;
    assert_eq!(make(Input(11, 12)).program.0, 11);
    assert_eq!(Once::<_, u16>::new(Input(13u8, 14)).offset, 14);
}
