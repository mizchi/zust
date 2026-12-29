// A method called through a bound with trait arguments, `C: Desc<Class>`, where several blanket impls of the trait are
// for C's type or could be: the one with those arguments whose own bounds hold (jni's descriptors).

struct Str(i32);
impl AsRef<Str> for Str {
    fn as_ref(&self) -> &Str {
        self
    }
}
struct Class(i32);
impl AsRef<Class> for Class {
    fn as_ref(&self) -> &Class {
        self
    }
}
struct Auto<T>(T);
impl<T> AsRef<T> for Auto<T> {
    fn as_ref(&self) -> &T {
        &self.0
    }
}

struct Env(i32);
trait Desc<T> {
    type Output: AsRef<T>;
    fn lookup(self, env: &mut Env) -> Result<Self::Output, String>;
}
impl<T: AsRef<Str>> Desc<Class> for T {
    type Output = Auto<Class>;
    fn lookup(self, env: &mut Env) -> Result<Auto<Class>, String> {
        env.0 += 1;
        Ok(Auto(Class(self.as_ref().0 + env.0 + 100)))
    }
}
impl<T: AsRef<T>> Desc<T> for T {
    type Output = Self;
    fn lookup(self, _: &mut Env) -> Result<T, String> {
        Ok(self)
    }
}

impl Env {
    fn method<C: Desc<Class>>(&mut self, class: C) -> Result<i32, String> {
        let class = class.lookup(self)?;
        Ok(class.as_ref().0)
    }
    fn path<C: Desc<Class>>(&mut self, class: C) -> Result<i32, String> {
        let class = C::lookup(class, self)?;
        Ok(class.as_ref().0)
    }
    fn of_the_trait<C: Desc<Class>>(&mut self, class: C) -> Result<i32, String> {
        let class = Desc::<Class>::lookup(class, self)?;
        Ok(class.as_ref().0)
    }
}

trait Pair<T> {
    type Output;
    fn pair(self) -> (i32, Self::Output);
}
impl<T: AsRef<Str>> Pair<Class> for T {
    type Output = i32;
    fn pair(self) -> (i32, i32) {
        (self.as_ref().0 + 100, 5)
    }
}
impl<T: AsRef<T>> Pair<T> for T {
    type Output = Self;
    fn pair(self) -> (i32, T) {
        (1, self)
    }
}
fn first<C: Pair<Class>>(c: C) -> i32 {
    C::pair(c).0
}

fn main() {
    let mut env = Env(1);
    println!("{:?} {:?}", env.method(Class(3)), env.method(Str(4)));
    println!("{:?} {:?}", env.path(Class(3)), env.path(Str(4)));
    println!("{:?} {:?}", env.of_the_trait(Class(3)), env.of_the_trait(Str(4)));
    println!("{} {}", first(Class(3)), first(Str(4)));
    println!("{}", Desc::<Class>::lookup(Class(7), &mut env).unwrap().0);
}
