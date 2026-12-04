pub struct Wrapper<T>(T);

impl<T> Wrapper<T> {
    #[unsafe(export_name = "zust_generic_method_probe")]
    pub fn value() {}
}

fn main() {}
