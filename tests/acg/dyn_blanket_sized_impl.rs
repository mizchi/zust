// A blanket impl's parameter is implicitly Sized: `impl<T> Ext for T` is not `dyn Base`'s, so `x.addr()` of
// `x: &dyn Base` autorefs and takes Self = `&dyn Base`. A `?Sized` impl (bound or where clause) takes the object.
trait Base {
    fn value(&self) -> u8;
}

impl Base for u8 {
    fn value(&self) -> u8 {
        *self
    }
}

trait Ext {
    fn addr(&self) -> *const Self;
}

impl<T> Ext for T {
    fn addr(&self) -> *const T {
        self
    }
}

trait ObjectExt {
    fn object_addr(&self) -> *const Self;
}

impl<T: ?Sized> ObjectExt for T {
    fn object_addr(&self) -> *const T {
        self
    }
}

trait WhereExt {
    fn where_addr(&self) -> *const Self;
}

impl<T> WhereExt for T
where
    T: ?Sized,
{
    fn where_addr(&self) -> *const T {
        self
    }
}

fn check(x: &dyn Base) {
    let outer: *const &dyn Base = x.addr();
    let object: *const dyn Base = x.object_addr();
    let by_where: *const dyn Base = x.where_addr();
    let through = unsafe { (**outer).value() };
    let direct = unsafe { (*object).value() };
    let clause = unsafe { (*by_where).value() };
    println!("{through} {direct} {clause}");
}

fn main() {
    check(&7u8);
}
