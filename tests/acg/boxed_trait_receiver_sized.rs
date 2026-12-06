trait Measured {
    fn number(&self) -> u32;
}

impl Measured for u32 {
    fn number(&self) -> u32 {
        *self
    }
}

trait Count {
    fn count(self) -> u32;
}

impl<T: Measured> Count for Box<T> {
    fn count(self) -> u32 {
        self.number() + 1
    }
}

impl Count for Box<dyn Measured> {
    fn count(self) -> u32 {
        self.number() + 2
    }
}

trait ReadNumber {
    fn read_number(self) -> u32;
}

impl<T: Measured + ?Sized> ReadNumber for Box<T> {
    fn read_number(self) -> u32 {
        self.number() + 3
    }
}

fn main() {
    let erased: Box<dyn Measured> = Box::new(29u32);
    let another: Box<dyn Measured> = Box::new(29u32);
    let direct: Box<dyn Measured> = Box::new(29u32);
    println!("{} {} {} {}", Count::count(Box::new(29u32)), Count::count(erased), ReadNumber::read_number(another), direct.count());
}
