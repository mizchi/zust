use std::marker::PhantomData;

struct Pick<T>(PhantomData<T>);
struct Extra<T>(T);

impl<T> From<Extra<T>> for f64 {
    fn from(_: Extra<T>) -> Self {
        3.0
    }
}

trait Primary {
    fn pick(&self) -> u8;
}

impl<T: From<String>> Primary for &&Pick<T> {
    fn pick(&self) -> u8 {
        1
    }
}

trait Fallback {
    fn pick(&self) -> u8;
}

impl<T: std::str::FromStr> Fallback for &Pick<T> {
    fn pick(&self) -> u8 {
        2
    }
}

trait Exact {
    fn exact(&self) -> u8;
}

impl<T: From<Extra<u16>>> Exact for &&Pick<T> {
    fn exact(&self) -> u8 {
        3
    }
}

trait Lossless {
    fn lossless(&self) -> u8;
}

impl<T: From<i16>> Lossless for &&Pick<T> {
    fn lossless(&self) -> u8 {
        4
    }
}

fn main() {
    let number = Pick::<f64>(PhantomData);
    let text = Pick::<String>(PhantomData);
    println!("{} {}", (&&&number).pick(), (&&&text).pick());
    println!("{} {}", (&&&number).exact(), (&&&number).lossless());
}
