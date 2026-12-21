// A callback's parameter of an iterator's item in generic code, of the fn's 65th type parameter and its Item: the
// bound's method, as of the first type parameters (a program's trait for i32 whose `abs` the bound chooses, not i32's)
trait Mark { fn abs(self) -> i32; }
impl Mark for i32 { fn abs(self) -> i32 { 99 } }
impl Mark for &i32 { fn abs(self) -> i32 { 98 } }
fn wide<T0, T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, T17, T18, T19, T20, T21, T22, T23, T24, T25, T26, T27, T28, T29, T30, T31, T32, T33, T34, T35, T36, T37, T38, T39, T40, T41, T42, T43, T44, T45, T46, T47, T48, T49, T50, T51, T52, T53, T54, T55, T56, T57, T58, T59, T60, T61, T62, T63, T: Mark, I: Iterator<Item = T>>(i: I) -> Vec<i32> { i.map(|x| x.abs()).collect() }
fn items<T0, T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16, T17, T18, T19, T20, T21, T22, T23, T24, T25, T26, T27, T28, T29, T30, T31, T32, T33, T34, T35, T36, T37, T38, T39, T40, T41, T42, T43, T44, T45, T46, T47, T48, T49, T50, T51, T52, T53, T54, T55, T56, T57, T58, T59, T60, T61, T62, T63, I: Iterator>(i: I) -> Vec<i32> where I::Item: Mark { i.map(|x| x.abs()).collect() }
fn narrow<T: Mark, I: Iterator<Item = T>>(i: I) -> Vec<i32> { i.map(|x| x.abs()).collect() }
fn main() {
    let v = vec![1, -2];
    println!("{:?}", wide::<(), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), i32, _>(v.clone().into_iter()));
    println!("{:?}", items::<(), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), (), _>(v.iter()));
    println!("{:?}", narrow(v.into_iter()));
}
