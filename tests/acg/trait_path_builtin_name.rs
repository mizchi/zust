trait Tr {
    fn sqrt(&self) -> u32 {
        100
    }
    fn is_nan(&self) -> u32 {
        102
    }
}
impl Tr for f64 {}
trait StrTest {
    fn is_null(&self) -> u32;
}
impl StrTest for &str {
    fn is_null(&self) -> u32 {
        3
    }
}
impl StrTest for str {
    fn is_null(&self) -> u32 {
        4
    }
}
trait Scalar {
    fn abs(self) -> f64;
}
impl Scalar for &mut f64 {
    fn abs(self) -> f64 {
        200.0
    }
}
trait Label {
    fn sqrt(&self) -> &'static str;
}
impl Label for f64 {
    fn sqrt(&self) -> &'static str {
        "root"
    }
}

trait UnitRoot {
    fn sqrt(&self) -> u32;
}
impl UnitRoot for () {
    fn sqrt(&self) -> u32 {
        42
    }
}

fn main() {
    println!("{}", UnitRoot::sqrt(&()));
    let mut f = 4.0f64;
    let label = Label::sqrt(&f);
    println!("{}", label.len());
    println!(
        "{:?} {:?} {:?} {:?} {:?}",
        Tr::sqrt(&f),
        Tr::is_nan(&mut f),
        StrTest::is_null("hello"),
        StrTest::is_null(&"hello"),
        Scalar::abs(&mut f)
    );
}
