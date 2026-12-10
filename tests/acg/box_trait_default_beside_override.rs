trait Schedule {
    fn schedule(&self) -> u32;

    fn wake(&self) -> u32 {
        self.schedule() + 100
    }
}

struct UsesDefault(u32);
struct Overrides(u32);
struct DerefTarget(u32);

impl Schedule for Box<UsesDefault> {
    fn schedule(&self) -> u32 {
        self.0
    }
}

impl Schedule for Box<Overrides> {
    fn schedule(&self) -> u32 {
        self.0
    }

    fn wake(&self) -> u32 {
        self.schedule() + 200
    }
}

impl DerefTarget {
    fn wake(&self) -> u32 {
        self.0 + 300
    }
}

fn wake<T: Schedule>(receiver: &T) -> u32 {
    receiver.wake()
}

fn main() {
    let default = Box::new(UsesDefault(1));
    let override_receiver = Box::new(Overrides(2));
    let target = Box::new(DerefTarget(3));
    println!("{} {} {}", wake(&default), wake(&override_receiver), target.wake());
}
