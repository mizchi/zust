trait Encode {
    type Wire;
    fn encode(self) -> Self::Wire;
}

impl Encode for usize {
    type Wire = Word;
    fn encode(self) -> u32 {
        self as u32
    }
}

trait EncodeSlice {
    type Wire;
}
impl EncodeSlice for usize {
    type Wire = (u32, u32);
}

trait Return {
    type Wire;
    fn pack(self) -> Self::Wire;
}

impl<T: Encode> Return for T {
    type Wire = T::Wire;
    fn pack(self) -> Self::Wire {
        self.encode()
    }
}

struct Output<T>(T);

fn export(value: usize) -> Output<<usize as Return>::Wire> {
    Output(<usize as Return>::pack(value))
}

fn main() {
    println!("{}", export(19).0);
}

type Word = u32;
