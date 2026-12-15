struct Array;

macro_rules! impl_reborrow {
    () => {
        impl Array {
            fn reborrow<'dst>(&self, dst: &'dst mut [u8]) -> &'dst mut [u8] {
                let dst = &mut *dst;
                dst
            }
        }
    };
}

impl_reborrow!();

fn main() {
    let mut bytes = [7u8];
    assert_eq!(Array.reborrow(&mut bytes)[0], 7);
}
