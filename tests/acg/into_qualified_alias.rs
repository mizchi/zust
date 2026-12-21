mod m {
    #[derive(Debug)]
    pub struct W(pub u8);
    impl From<u8> for W {
        fn from(x: u8) -> W {
            W(x)
        }
    }
}
type W2 = m::W;
fn w3(x: impl Into<crate::W2>) -> W2 {
    x.into()
}
fn w4(x: impl Into<self::W2>) -> W2 {
    x.into()
}
mod inner {
    pub fn w3(x: impl Into<super::W2>) -> super::W2 {
        x.into()
    }
}
fn main() {
    println!("{:?} {:?} {:?}", w3(2u8), w4(3u8), inner::w3(4u8));
}
