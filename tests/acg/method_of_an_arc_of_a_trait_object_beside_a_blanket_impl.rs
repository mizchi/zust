// An Rc or Arc of a trait object has std's trait where the object has it (`impl<T: Error + ?Sized> Error for
// Arc<T>`): `Arc<dyn Report>` is no Error, so the blanket `impl<E: Error> Report for E` is not its, and
// `self.arc.report()` calls the object's method (signal-hook's `Arc<dyn SelfPipeWrite>` beside `impl<W: AsFd ..>`)
use std::error::Error;
use std::fmt::{self, Debug, Display};
use std::rc::Rc;
use std::sync::Arc;

trait Report: Debug {
    fn report(&self) -> String;
}

impl<E: Error> Report for E {
    fn report(&self) -> String {
        format!("error: {} (source: {})", self, self.source().is_some())
    }
}

#[derive(Debug)]
struct Broken(u8);

impl Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "broken {}", self.0)
    }
}

impl Error for Broken {}

struct Reports {
    arc: Arc<dyn Report>,
    rc: Rc<dyn Report>,
}

impl Reports {
    fn new<R: 'static + Report>(a: R, b: R) -> Self {
        Reports { arc: Arc::new(a), rc: Rc::new(b) }
    }
    fn all(&self) -> String {
        format!("{} / {}", self.arc.report(), self.rc.report())
    }
}

fn main() {
    let r = Reports::new(Broken(1), Broken(2));
    println!("{}", r.all());
    let shared: Arc<dyn Report> = Arc::new(Broken(3));
    println!("{} {:?}", shared.report(), shared);
    let direct = Arc::new(Broken(4));
    println!("{}", direct.report());
}
