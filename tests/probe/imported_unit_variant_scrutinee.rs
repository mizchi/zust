#[derive(PartialEq, Eq)]
enum Flavor {
    Cocoa,
    Vanilla,
}
use Flavor::*;

const FAVORITE: Flavor = Vanilla;

enum Seat {
    Open,
    Reserved,
}
use Seat::Reserved;
const Open: u8 = 3;

fn main() {
    assert_eq!(match Vanilla { FAVORITE => 1, _ => 2 }, 1);
    assert!(matches!(Cocoa, Flavor::Cocoa));
    assert!(matches!(Reserved, Seat::Reserved));
    assert!(matches!(Open, 3));
}
