struct Trace(u32);
impl Drop for Trace {
    fn drop(&mut self) { println!("drop {}", self.0); }
}

fn main() {
    println!("{} {} {}", SELECTED, center()[0].0, LAST.unwrap());
    let xs = [Trace(1), Trace(2), Trace(3), Trace(4), Trace(5), Trace(6)];
    let [_, middle @ .., _] = xs;
    let mid: [Trace; 4] = middle;
    println!("{} {}", mid[0].0, mid[3].0);
    drop(mid);

    let mut a = [1, 2, 3, 4];
    let [_, ref mut inner @ .., _] = a;
    let pair: &mut [i32; 2] = inner;
    pair[1] = 9;
    let [_, _, tail @ ..] = &a;
    let end: &[i32; 2] = tail;
    println!("{} {}", end[0], end[1]);
    let [_, empty @ .., _] = [1, 2];
    let none: [i32; 0] = empty;
    println!("{}", none.len());
}

struct Word(u8);
const fn selected() -> u8 {
    let [_, Word(x), ..] = [Word(7), Word(9), Word(15)];
    x
}
static SELECTED: u8 = selected();

const fn center() -> &'static [Word; 2] {
    let [_, ref inner @ .., _] = [Word(1), Word(2), Word(3), Word(4)];
    inner
}

const fn last() -> Option<&'static u8> {
    match &[Word(1), Word(2), Word(3)] as &[_] {
        [_, .., Word(value)] => Some(value),
        _ => None,
    }
}
static LAST: Option<&u8> = last();
