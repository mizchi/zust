struct Plain;
trait PlainChoice: Sized {
    fn choice(&self) -> Plain {
        Plain
    }
}
impl<T> PlainChoice for &T where
    T: ?Sized + std::fmt::Display + std::fmt::Debug + Send + Sync + 'static
{
}
impl Plain {
    fn value<T: std::fmt::Display>(self, _: T) -> usize {
        1
    }
}
struct Special;
trait SpecialChoice: Sized {
    fn choice(&self) -> Special {
        Special
    }
}
impl<E> SpecialChoice for E where E: Into<Report> {}
impl Special {
    fn value<E: Into<Report>>(self, _: E) -> usize {
        2
    }
}
struct Report;
impl From<u32> for Report {
    fn from(_: u32) -> Self {
        Report
    }
}
fn main() {
    let text = String::from("x");
    let num = 42u32;
    let report = Report;
    println!(
        "{} {} {}",
        (&text).choice().value(text),
        (&num).choice().value(num),
        (&report).choice().value(report)
    );
}
