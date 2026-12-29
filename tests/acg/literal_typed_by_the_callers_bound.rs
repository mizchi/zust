// The trait's arguments in a type parameter's bound type the arguments of a method call on it, in the instance too: a
// number literal behind the borrow has the bound's type, whatever type the impl would take.
use std::any::type_name;

trait FnLike<A, R> {
    fn call(&self, arg: A) -> R;
}

struct Identity;

impl<'a, T> FnLike<&'a T, &'a T> for Identity {
    fn call(&self, arg: &'a T) -> &'a T {
        arg
    }
}

struct Named;

impl<T> FnLike<T, &'static str> for Named {
    fn call(&self, _: T) -> &'static str {
        type_name::<T>()
    }
}

impl<T> FnLike<(T, T), (T, T)> for u8 {
    fn call(&self, arg: (T, T)) -> (T, T) {
        arg
    }
}

fn borrowed<F>(f: F) -> usize
where
    F: for<'a> FnLike<&'a isize, &'a isize>,
{
    let x = 3;
    let y = f.call(&x);
    assert_eq!(3, *y);
    std::mem::size_of_val(y)
}

fn owned<F: FnLike<u16, &'static str>>(f: &F) -> &'static str {
    let x = 3;
    f.call(x)
}

fn in_a_closure<F: FnLike<i64, &'static str>>(f: F) -> String {
    let g = || {
        let x = 3;
        f.call(x)
    };
    g().to_string()
}

fn of_a_number<F: FnLike<(u64, u64), (u64, u64)>>(f: F) -> usize {
    let x = 7;
    let pair = f.call((x, 1));
    std::mem::size_of_val(&pair)
}

fn main() {
    println!("{}", borrowed(Identity));
    println!("{}", owned(&Named));
    println!("{}", in_a_closure(Named));
    println!("{}", of_a_number(2u8));
}
