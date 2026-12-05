// `Self::Value::try_from(x)` where the associated type is an integer here (serde's `int_to_int!` visitors).
trait Error: Sized + std::fmt::Debug {
    fn invalid(v: i64) -> Self;
}
#[derive(Debug)]
struct E1(i64);
impl Error for E1 {
    fn invalid(v: i64) -> Self {
        E1(v)
    }
}
trait Visitor: Sized {
    type Value;
    fn visit_i64<E: Error>(self, v: i64) -> Result<Self::Value, E>;
    fn visit_u64<E: Error>(self, v: u64) -> Result<Self::Value, E>;
}
macro_rules! imp {
    ($primitive:ident, $name:ident) => {
        struct $name;
        impl Visitor for $name {
            type Value = $primitive;
            fn visit_i64<E: Error>(self, v: i64) -> Result<Self::Value, E> {
                Self::Value::try_from(v as i64).map_err(|_| Error::invalid(v as i64))
            }
            fn visit_u64<E: Error>(self, v: u64) -> Result<Self::Value, E> {
                if let Ok(v) = $primitive::try_from(v as u64) {
                    return Ok(v);
                }
                Err(Error::invalid(v as i64))
            }
        }
    };
}
imp!(u8, V8);
imp!(i16, V16);
imp!(usize, VU);
fn main() {
    println!("{:?} {:?}", V8.visit_i64::<E1>(7), V8.visit_i64::<E1>(300));
    println!("{:?} {:?}", V16.visit_i64::<E1>(-7), V16.visit_u64::<E1>(70000));
    println!("{:?} {:?}", VU.visit_i64::<E1>(-1), VU.visit_u64::<E1>(9));
}
