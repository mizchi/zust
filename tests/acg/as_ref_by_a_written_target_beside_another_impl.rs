// `AsRef::<str>::as_ref(&u)` and `Get::<[u8]>::get(&u)`: the impl whose trait argument is written, not the first one of
// the type; and `To::null()` of a type parameter, the trait's function and not std's `ptr::null`.

use std::sync::Arc;

struct U(String);
trait Get<T: ?Sized> {
    fn get(&self) -> &T;
}
impl Get<str> for U {
    fn get(&self) -> &str {
        &self.0
    }
}
impl Get<[u8]> for U {
    fn get(&self) -> &[u8] {
        self.0.as_bytes()
    }
}
impl AsRef<str> for U {
    fn as_ref(&self) -> &str {
        &self.0
    }
}
impl AsRef<[u8]> for U {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

#[derive(Debug, Default)]
struct Object(i32);
trait Reference: Sized {
    type Kind: Reference + Default;
    fn null() -> Self::Kind {
        Self::Kind::default()
    }
    fn is_null(&self) -> bool;
}
impl Reference for Object {
    type Kind = Object;
    fn is_null(&self) -> bool {
        self.0 == 0
    }
}
fn cast<To: Reference>(o: impl Reference) -> Result<To::Kind, i32> {
    if o.is_null() {
        return Ok(To::null());
    }
    Err(3)
}

fn main() {
    let u = U("ab".into());
    let a: Arc<str> = Arc::from(Get::<str>::get(&u));
    let b: Arc<[u8]> = Arc::from(AsRef::<[u8]>::as_ref(&u));
    let c: Arc<str> = AsRef::<str>::as_ref(&u).into();
    println!("{a} {b:?} {c}");
    println!("{} {:?}", Get::<str>::get(&u).len(), Get::<[u8]>::get(&u).first());
    println!("{:?} {:?}", cast::<Object>(Object(0)), cast::<Object>(Object(2)));
}
