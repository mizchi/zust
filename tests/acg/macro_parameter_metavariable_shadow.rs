macro_rules! helpers {
    ($module:ident) => {
        helpers!($module, value, value as u32);
    };
    ($module:ident, $input:ident, $convert:expr) => {
        mod $module {
            pub fn decode(value: &mut u32, raw: u64) {
                let $input = raw;
                *value = $convert;
            }

            pub fn unrelated(value: u32) -> u32 {
                value + 1
            }
        }
    };
}

helpers!(generated);

fn main() {
    let mut value = 0u32;
    generated::decode(&mut value, 42);
    println!("{} {}", value, generated::unrelated(value));
}
