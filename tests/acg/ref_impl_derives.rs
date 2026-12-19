// Derives over references to types whose trait is implemented only for the reference (`impl Debug for &X`), and
// OnceLock's Debug while another thread initializes it
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

struct X;
impl fmt::Debug for &X {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "refX")
    }
}

struct Z(u8);
impl PartialEq for &Z {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl Hash for &Z {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.0.hash(h)
    }
}

#[allow(dead_code)]
#[derive(Debug)]
struct S(&'static X);

#[derive(PartialEq, Hash)]
struct T<'a> {
    z: &'a Z,
}

static XV: X = X;

fn main() {
    println!("{:?}", S(&XV));
    let (a, b, c) = (Z(1), Z(1), Z(2));
    println!("{} {}", T { z: &a } == T { z: &b }, T { z: &a } == T { z: &c });
    let mut h1 = std::collections::hash_map::DefaultHasher::new();
    let mut h2 = std::collections::hash_map::DefaultHasher::new();
    T { z: &a }.hash(&mut h1);
    T { z: &b }.hash(&mut h2);
    println!("{}", h1.finish() == h2.finish());

    let cell: Arc<OnceLock<u32>> = Arc::new(OnceLock::new());
    println!("{:?}", cell);
    let other = Arc::clone(&cell);
    let t = std::thread::spawn(move || {
        other.get_or_init(|| 7);
        format!("{:?}", other)
    });
    let seen = t.join().unwrap();
    println!("{} {:?}", seen, cell);
}
