trait Size {
    const N: usize;
}
struct Owner;
const fn take(n: usize) -> usize {
    n
}
impl Size for Owner {
    const N: usize = take({
        const DATA: &[usize] = &[
            {
                #[repr(C)]
                struct Local {
                    a: u32,
                }
                impl Size for Local {
                    const N: usize = std::mem::size_of::<Self>();
                }
                Local::N
            },
            {
                #[repr(C)]
                struct Local {
                    b: u8,
                }
                impl Size for Local {
                    const N: usize = std::mem::size_of::<Self>();
                }
                Local::N
            },
        ];
        DATA[0] + DATA[1]
    });
}
const DATA: [usize; 2] = [
    {
        struct Field(u8);
        std::mem::size_of::<Field>()
    },
    {
        struct Field(u16);
        std::mem::size_of::<Field>()
    },
];
fn main() {
    println!("{} {:?}", Owner::N, DATA);
}
