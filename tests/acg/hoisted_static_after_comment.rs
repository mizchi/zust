static NUMBER: u32 = 0;
static OTHER: u32 = 0;

fn main() {
    static NUMBER: u32 = 7;
    static OTHER: u32 = 9;
    // Read the first value.
    let first = {
        // See configuration::NUMBER.
        NUMBER.count_ones()
    };
    let second = {
        // Consider a qualified name such as u32::
        OTHER.count_ones()
    };
    println!("{first} {second}");
}
