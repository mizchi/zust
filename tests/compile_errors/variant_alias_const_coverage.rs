#[derive(PartialEq, Eq)]
enum Direction { North, South, West }
use Direction::South as down;
const SOUTH: Direction = down;
fn main() {
    match Some(Direction::North) {
        Some(Direction::North) | Some(SOUTH) | None => (),
    }
}
