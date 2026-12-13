#[derive(Debug, PartialEq)]
enum Failure {
    Missing,
    Empty,
}

impl Failure {
    fn pending(input: Option<&[u8]>) -> Self {
        match input {
            None => Self::Missing,
            Some(_) => Self::Empty,
        }
    }
}

fn patch(working: &mut [u8], start: usize) -> Result<usize, Failure> {
    let rest = match working.get_mut(start..) {
        Some([first, rest @ ..]) => {
            *first = 4;
            rest
        }
        other => return Err(Failure::pending(other.as_deref())),
    };
    rest.fill(8);
    Ok(rest.len())
}

fn main() {
    let mut working = [1, 2, 3];
    assert_eq!(patch(&mut working, 1), Ok(1));
    assert_eq!(working, [1, 4, 8]);
    assert_eq!(patch(&mut working, 3), Err(Failure::Empty));
    assert_eq!(patch(&mut working, 4), Err(Failure::Missing));
    let mut option = Some(&mut working[..]);
    option.as_deref_mut().unwrap()[1] = 9;
    assert_eq!(option.as_deref(), Some(&[1, 9, 8][..]));
    assert!(None::<&mut [u8]>.as_deref().is_none());

}
