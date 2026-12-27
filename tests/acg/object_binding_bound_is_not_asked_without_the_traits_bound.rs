use std::fmt;
use std::sync::Arc;

// `Arc<dyn Strat<Value = T>>` with `type Value: Debug`: neither the struct nor `Arc::clone` of it asks `T: Debug`,
// as no bound there asks the object to be a Strat (proptest's BoxedStrategy)
trait Tree {
    type Value;
    fn current(&self) -> Self::Value;
}

impl<T: Tree + ?Sized> Tree for Box<T> {
    type Value = T::Value;
    fn current(&self) -> T::Value {
        (**self).current()
    }
}

trait Strat: fmt::Debug {
    type Tree: Tree<Value = Self::Value>;
    type Value: fmt::Debug;
    fn new_tree(&self) -> Self::Tree;
}

type BoxedTree<T> = Box<dyn Tree<Value = T>>;

#[derive(Debug)]
struct Boxed<T>(Arc<dyn Strat<Value = T, Tree = BoxedTree<T>>>);

impl<T> Clone for Boxed<T> {
    fn clone(&self) -> Self {
        Boxed(Arc::clone(&self.0))
    }
}

// (and one no value is made of: its derived Debug and its Clone are checked for any T)
#[derive(Debug)]
struct SyncBoxed<T>(Arc<dyn Strat<Value = T, Tree = BoxedTree<T>> + Sync + Send>);

impl<T> Clone for SyncBoxed<T> {
    fn clone(&self) -> Self {
        SyncBoxed(Arc::clone(&self.0))
    }
}

fn shared<T>(b: &Boxed<T>) -> usize {
    Arc::strong_count(&b.clone().0)
}

struct Just(i32);

impl Tree for Just {
    type Value = i32;
    fn current(&self) -> i32 {
        self.0
    }
}

#[derive(Debug)]
struct Seed(i32);

impl Strat for Seed {
    type Tree = BoxedTree<i32>;
    type Value = i32;
    fn new_tree(&self) -> BoxedTree<i32> {
        Box::new(Just(self.0 * 2))
    }
}

fn main() {
    let b: Boxed<i32> = Boxed(Arc::new(Seed(21)));
    let c = b.clone();
    println!("{:?} {} {}", c, shared(&c), Arc::strong_count(&b.0));
    println!("{}", Seed(4).new_tree().current());
}
