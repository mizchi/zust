#![crate_name = "metadata_paths"]

static ROOT: &str = module_path!();

macro_rules! make_path {
    () => {
        static FROM_MACRO: &str = module_path!();
    };
}

mod outer {
    use core::module_path as location;

    pub static INLINE: &str = location!();
    make_path!();

    pub fn print() {
        println!("{} {} {}", INLINE, FROM_MACRO, core::module_path!());
    }

    pub mod inner {
        pub static NESTED: &str = std::module_path!();
    }
}

fn main() {
    println!("{}", ROOT);
    outer::print();
    println!("{}", outer::inner::NESTED);

    macro_rules! module_path {
        () => {
            "local macro"
        };
    }
    println!("{} {}", module_path!(), ::std::module_path!());
}
