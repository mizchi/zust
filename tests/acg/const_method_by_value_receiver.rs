struct Point([u8; 3]);
struct Raw([u8; 3], u8);

impl Point {
    const fn make(x: u8) -> Self {
        Self([31, x, 33])
    }

    const fn raw(self, marker: i32) -> Raw {
        Raw(self.0, (marker >> 24) as u8)
    }
}

static RAW: Raw = Point::raw(Point::make(32), -2);

fn main() {
    println!("{:?} {}", RAW.0, RAW.1);
}
