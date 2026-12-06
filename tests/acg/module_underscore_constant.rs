mod settings {
    const _: () = assert!(true);
    const __: u8 = 7;
    const FIELD__: u8 = 11;

    pub static VALUES: [u8; 3] = [__, FIELD__, __];
}

mod defaults {
    const __: u8 = 13;
    const FIELD__: u8 = 17;

    pub static VALUES: [u8; 3] = [__, FIELD__, __];
}

fn main() {
    println!("{:?}", settings::VALUES);
    println!("{:?}", defaults::VALUES);
}
