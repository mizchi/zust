trait Base {
    fn number(&self) -> u32;
}

impl<T: Clone> Base for T {
    fn number(&self) -> u32 {
        12
    }
}

trait Child: Base {
    fn number(&self) -> u32;
    fn other(&self) -> u32;
}

#[derive(Clone)]
struct Data;

impl Child for Data {
    fn number(&self) -> u32 {
        24
    }

    fn other(&self) -> u32 {
        30
    }
}

fn base_number<T: ?Sized + Base>(value: &T) -> u32 {
    <T as Base>::number(value)
}

fn child_number<T: ?Sized + Child>(value: &T) -> u32 {
    <T as Child>::number(value)
}

fn main() {
    let value: &dyn Child = &Data;
    let send_value: &(dyn Child + Send) = &Data;
    println!("{} {} {}", base_number(value), child_number(value), value.other());
    println!("{} {} {}", base_number(send_value), child_number(send_value), send_value.other());
}
