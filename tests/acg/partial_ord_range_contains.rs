#[derive(PartialEq, PartialOrd)]
struct Measure(u8);

fn main() {
    let readings = 0.0f64..1.0;
    println!("{} {} {}", readings.contains(&0.25), readings.contains(&1.0), readings.contains(&f64::NAN));
    println!("{} {} {}", (1.0f32..).contains(&2.0), (..2.0f32).contains(&2.0), (..=2.0f32).contains(&2.0));
    let interval = Measure(1)..=Measure(3);
    println!("{} {}", interval.contains(&Measure(2)), interval.is_empty());
    let mut done = 4u32..=4;
    let _ = done.next();
    println!("{} {}", done.contains(&4), done.is_empty());
}
