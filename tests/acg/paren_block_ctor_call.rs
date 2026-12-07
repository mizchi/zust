// `({ Out::_0 })(out)`, tokio's `select!` expansion: the block yields the variant's constructor
mod util {
    #[derive(Debug)]
    pub enum Out<A, B> { _0(A), _1(B), Disabled }
}
fn pick(i: u8) -> util::Out<u8, &'static str> {
    match i {
        0 => ({ util::Out::_0 })(7),
        1 => ({ util::Out::_1 })("fast"),
        _ => util::Out::Disabled,
    }
}
fn main() {
    let k = ({ Option::Some })(6u8);
    println!("{:?} {:?} {:?} {:?}", k, pick(0), pick(1), pick(2));
}
