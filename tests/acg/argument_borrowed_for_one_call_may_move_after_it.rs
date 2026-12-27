// `env.get(&obj, f)` then `env.get(obj, f)`: a result with no type parameter or lifetime of the argument holds none of
// its borrow, though the argument's bound names a lifetime (`O: AsRef<Obj<'o>>`).

use std::marker::PhantomData;

struct Obj<'l>(i64, PhantomData<&'l ()>);
impl<'l> AsRef<Obj<'l>> for Obj<'l> {
    fn as_ref(&self) -> &Obj<'l> {
        self
    }
}

struct Field(i32);
trait Desc<'l, T> {
    fn look(self, env: &mut Env<'l>) -> i32;
}
impl<'l> Desc<'l, Field> for Field {
    fn look(self, _: &mut Env<'l>) -> i32 {
        self.0
    }
}

struct Env<'l>(i64, PhantomData<&'l ()>);
impl<'l> Env<'l> {
    fn get<'o, O, F>(&mut self, obj: O, f: F) -> i64
    where
        O: AsRef<Obj<'o>>,
        F: Desc<'l, Field>,
    {
        obj.as_ref().0 + f.look(self) as i64
    }
}

fn generic<'o, O: AsRef<Obj<'o>>>(obj: O) -> i64 {
    let mut env = Env(1, PhantomData);
    let n = env.get(&obj, Field(1));
    env.get(obj, Field(2)) + n
}

fn concrete(obj: Obj<'static>) -> i64 {
    let mut env = Env(1, PhantomData);
    let n = env.get(&obj, Field(1));
    env.get(obj, Field(2)) + n
}

fn main() {
    println!("{} {}", generic(Obj(3, PhantomData)), concrete(Obj(4, PhantomData)));
}
