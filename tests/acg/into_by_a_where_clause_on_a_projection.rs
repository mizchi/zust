// `x.into()` / `Into::into` of a type a where clause bounds with one `Into<X>`, other than a type parameter
// (`where S::Error: Into<BoxError>`, of an impl header or of the fn): X, as rustc's body takes the where clause; in a
// closure, also before the `?`s' defaults decide its error type (hyper-timeout's `map_err(Into::into)?`)
trait Svc {
    type Error;
    fn get(&self) -> Self::Error;
}
struct W<S>(S);
type BoxError = Box<dyn std::error::Error + Send + Sync>;
impl<S: Svc> W<S>
where
    S::Error: Into<BoxError>,
{
    fn proj(&self) -> usize {
        let v = self.0.get().into();
        v.to_string().len()
    }
    fn by_path(&self) -> usize {
        let r: Result<(), S::Error> = Err(self.0.get());
        let v = r.map_err(Into::into).unwrap_err();
        v.to_string().len()
    }
    fn in_closure(&self) -> Result<usize, std::io::Error> {
        let f = || {
            let r: Result<u8, S::Error> = Err(self.0.get());
            let v = r.map_err(Into::into)?;
            let w: u8 = "7".parse().map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "p"))?;
            Ok(v + w)
        };
        let out: Result<u8, BoxError> = f();
        Ok(out.unwrap_err().to_string().len())
    }
}
fn free_proj<S: Svc>(s: &S) -> usize
where
    S::Error: Into<Vec<u8>>,
{
    let v = s.get().into();
    v.len()
}

fn free_path<S: Svc>(s: &S) -> usize
where
    S::Error: Into<Vec<u8>>,
{
    let r: Result<(), S::Error> = Err(s.get());
    let v = r.map_err(Into::into).unwrap_err();
    v.len()
}

struct A;
impl Svc for A {
    type Error = &'static str;
    fn get(&self) -> &'static str { "abcd" }
}
fn main() {
    let w = W(A);
    println!("{} {} {:?}", w.proj(), w.by_path(), w.in_closure());
    println!("{} {}", free_proj(&A), free_path(&A));
}
