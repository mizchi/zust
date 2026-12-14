// `?` of an error that std's `From` impls convert: the integers widened, bool and char, `f32` to `f64`, integers to
// floats, `&str` to `String`, and literals that take the fn's error type
fn a(r: Result<u8, u8>) -> Result<u8, u32> { let x = r?; Ok(x) }
fn b(r: Result<u8, i8>) -> Result<u8, i64> { let x = r?; Ok(x) }
fn c(r: Result<u8, u16>) -> Result<u8, i32> { Ok(r?) }
fn d(r: Result<u8, bool>) -> Result<u8, u16> { Ok(r?) }
fn e(r: Result<u8, char>) -> Result<u8, u64> { Ok(r?) }
fn f(r: Result<u8, u8>) -> Result<u8, char> { Ok(r?) }
fn g(r: Result<u8, u16>) -> Result<u8, usize> { Ok(r?) }
fn h(r: Result<u8, i16>) -> Result<u8, isize> { Ok(r?) }
fn i(r: Result<u8, u64>) -> Result<u8, u128> { Ok(r?) }
fn j(r: Result<u8, i64>) -> Result<u8, i128> { Ok(r?) }
fn k(o: Option<u8>) -> Result<u8, i8> { Ok(o.ok_or(-3)?) }
fn l(o: Option<u8>) -> Result<u8, u8> { Ok(o.ok_or(200)?) }
fn m(o: Option<u8>) -> Result<u8, i64> { Ok(o.ok_or(-7)?) }
fn n(o: Option<u8>) -> Result<u8, f32> { Ok(o.ok_or(1.5)?) }
fn p(r: Result<u8, f32>) -> Result<u8, f64> { Ok(r?) }
fn q(r: Result<u8, u16>) -> Result<u8, f32> { Ok(r?) }
fn s(r: Result<u8, i32>) -> Result<u8, f64> { Ok(r?) }
fn t(r: Result<u8, bool>) -> Result<u8, f64> { Ok(r?) }
fn u(r: Result<u8, i8>) -> Result<u8, f32> { Ok(r?) }
fn v(o: Option<u8>) -> Result<u8, String> { Ok(o.ok_or("none")?) }
fn w(r: Result<u8, &str>) -> Result<u8, String> { Ok(r?) }
fn main() {
    println!("{:?} {:?} {:?} {:?} {:?}", a(Err(200)), b(Err(-5)), c(Err(65535)), d(Err(true)), e(Err('z')));
    println!("{:?} {:?} {:?} {:?} {:?}", f(Err(65)), g(Err(9)), h(Err(-300)), i(Err(u64::MAX)), j(Err(i64::MIN)));
    println!("{:?} {:?} {:?} {:?} {:?}", k(None), l(None), m(None), n(None), a(Ok(1)));
    println!("{:?} {:?} {:?} {:?} {:?}", p(Err(1.5)), q(Err(65535)), s(Err(-70000)), t(Err(true)), u(Err(-128)));
    println!("{:?} {:?} {:?}", v(None), w(Err("e")), v(Some(4)));
}
