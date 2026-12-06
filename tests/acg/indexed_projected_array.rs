trait Lanes<T> {
    fn lanes(self) -> T;
}

trait LanePack<M: Machine>: Lanes<[M::Lane; 2]> {}

trait Machine: Sized {
    type Lane: Copy;
    type Wide: LanePack<Self>;
    fn load(self, input: u32) -> Self::Wide;
}

struct Wide(u32);
impl Lanes<[u8; 4]> for Wide {
    fn lanes(self) -> [u8; 4] {
        [self.0 as u8 + 1; 4]
    }
}
impl Lanes<[u32; 2]> for Wide {
    fn lanes(self) -> [u32; 2] {
        [self.0 + 2; 2]
    }
}

struct Large;
impl LanePack<Large> for Wide {}
impl Machine for Large {
    type Lane = u32;
    type Wide = Wide;
    fn load(self, input: u32) -> Self::Wide {
        Wide(input)
    }
}

fn load<M: Machine>(machine: M, input: u32) -> M::Wide {
    machine.load(input)
}

fn take<M: Machine>(machine: M, input: u32) -> M::Lane {
    let packed = load(machine, input);
    packed.lanes()[0]
}

fn main() {
    println!("{}", take(Large, 7));
}
