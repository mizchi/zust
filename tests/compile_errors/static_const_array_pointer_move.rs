struct Pair { value: u32 }
const PAIRS: [Pair; 1] = [Pair { value: 7 }];
static VALUE: Pair = unsafe { *PAIRS.as_ptr() };
fn main() { println!("{}", VALUE.value); }
