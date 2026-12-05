use std::ops::Mul;

struct Inches(f64);
struct Step(u32);
struct Factor(f64);

impl Mul<Inches> for f64 {
    type Output = Inches;

    fn mul(self, rhs: Inches) -> Inches {
        Inches(self + rhs.0)
    }
}

impl Mul<&Step> for f64 {
    type Output = f64;

    fn mul(self, rhs: &Step) -> f64 {
        self - f64::from(rhs.0)
    }
}

impl core::ops::Add<Factor> for f64 {
    type Output = f64;

    fn add(self, rhs: Factor) -> f64 {
        self * rhs.0
    }
}

fn lhs(order: &mut u8) -> f64 {
    assert_eq!(*order, 0);
    *order = 1;
    5.0
}
fn rhs(order: &mut u8) -> Inches {
    assert_eq!(*order, 1);
    *order = 2;
    Inches(7.0)
}

fn main() {
    let mut order = 0;
    let result = lhs(&mut order) * rhs(&mut order);
    assert_eq!(order, 2);
    assert_eq!(result.0, 12.0);

    let scale: f64 = 10.0;
    assert_eq!(scale * &Step(2), 8.0);
    assert_eq!(scale + Factor(3.0), 30.0);
    assert_eq!(scale * 2.0, 20.0);
}
