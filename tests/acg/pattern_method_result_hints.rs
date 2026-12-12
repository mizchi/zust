struct Features;
struct Red(u8);
struct Blue(u8);

trait Get<T> {
    fn get(&self) -> Option<T>;
}

impl Get<()> for Features {
    fn get(&self) -> Option<()> { Some(()) }
}

impl Get<Red> for Features {
    fn get(&self) -> Option<Red> { Some(Red(4)) }
}

impl Get<Blue> for Features {
    fn get(&self) -> Option<Blue> { Some(Blue(7)) }
}

impl<A, B> Get<(A, B)> for Features
where
    Features: Get<A> + Get<B>,
{
    fn get(&self) -> Option<(A, B)> {
        match (self.get(), self.get()) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        }
    }
}

fn red_value(red: Red) -> u8 { red.0 }
fn blue_value(blue: Blue) -> u8 { blue.0 }

fn main() {
    if let Some(feature) = Features.get() {
        assert_eq!(red_value(feature), 4);
    }
    while let Some(feature) = Features.get() {
        assert_eq!(blue_value(feature), 7);
        break;
    }

    let values: Option<(Red, Blue)> = Features.get();
    let (red, blue) = values.unwrap();
    assert_eq!((red_value(red), blue_value(blue)), (4, 7));
}
