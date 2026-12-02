// A trait's method implemented for one instance of Arc (`impl Auto for Arc<dyn Ac>`) is not a method of another
// instance (`Arc<Pats>`): the probe goes on to what the Arc derefs to, the inherent `Pats::match_kind`
// (aho-corasick's `self.patterns.match_kind()`); on an `Arc<dyn Ac>` it is the trait's
use std::sync::Arc;
#[derive(Debug, Clone, Copy)]
enum K {
    A,
    B,
}
trait Auto {
    fn match_kind(&self) -> K;
}
trait Ac: Send + Sync {
    fn mk(&self) -> K;
}
impl Auto for Arc<dyn Ac> {
    fn match_kind(&self) -> K {
        (**self).mk()
    }
}
struct Pats {
    k: K,
}
impl Pats {
    fn match_kind(&self) -> &K {
        &self.k
    }
}
struct S {
    patterns: Arc<Pats>,
}
impl S {
    fn match_kind(&self) -> &K {
        self.patterns.match_kind()
    }
}
struct Q;
impl Ac for Q {
    fn mk(&self) -> K {
        K::B
    }
}
fn main() {
    let s = S { patterns: Arc::new(Pats { k: K::A }) };
    println!("{:?}", s.match_kind());
    let d: Arc<dyn Ac> = Arc::new(Q);
    println!("{:?}", d.match_kind());
}
