struct Param {
    name: String,
    ty: u32,
}
trait Encoder {
    fn encode(&mut self, ty: &u32) -> Result<u32, String>;
    fn params<'a>(&mut self, ps: &'a [Param]) -> Result<Vec<(&'a str, u32)>, String> {
        ps.iter()
            .map(|p| Ok((p.name.as_str(), self.encode(&p.ty)?)))
            .collect::<Result<_, _>>()
    }
}
struct Enc;
impl Encoder for Enc {
    fn encode(&mut self, ty: &u32) -> Result<u32, String> {
        Ok(*ty)
    }
}
fn main() {
    println!(
        "{:?}",
        Enc.params(&[Param {
            name: String::from("a"),
            ty: 42
        }])
    );
}
