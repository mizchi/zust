use std::cell::RefCell;
use std::rc::{Rc, Weak};

struct Node {
    name: String,
    parent: RefCell<Weak<Node>>,
    kids: RefCell<Vec<Rc<Node>>>,
}

impl Drop for Node {
    fn drop(&mut self) {
        // a child's weak pointer to the parent being dropped: upgrade is None
        let up = self.parent.borrow().upgrade().map(|p| p.name.clone());
        println!("drop {} parent={:?}", self.name, up);
    }
}

struct Loud(u32);
impl Drop for Loud {
    fn drop(&mut self) {
        println!("loud {} gone", self.0);
    }
}

trait Speak {
    fn say(&self) -> String;
}
impl Speak for Loud {
    fn say(&self) -> String {
        format!("loud {}", self.0)
    }
}

fn default_value<T: Default>() -> T {
    T::default()
}

fn main() {
    assert!(default_value::<Weak<u8>>().upgrade().is_none());
    assert!(std::rc::Weak::<u8>::new().upgrade().is_none());
    // counts
    let a = Rc::new(5);
    println!("{} {}", Rc::strong_count(&a), Rc::weak_count(&a));
    let w = Rc::downgrade(&a);
    let w2 = w.clone();
    println!("{} {} {} {}", Rc::strong_count(&a), Rc::weak_count(&a), w.strong_count(), w.weak_count());
    println!("{:?} {:?}", w.upgrade(), w);
    {
        let b = w.upgrade().unwrap();
        println!("{} {}", Rc::strong_count(&b), Rc::weak_count(&b));
    }
    drop(w2);
    println!("{} {}", Rc::strong_count(&a), Rc::weak_count(&a));
    println!("{}", w.ptr_eq(&Rc::downgrade(&a)));
    drop(a);
    println!("{:?} {} {}", w.upgrade(), w.strong_count(), w.weak_count());

    // Weak::new
    let n: Weak<String> = Weak::new();
    println!("{:?} {} {}", n.upgrade(), n.strong_count(), n.weak_count());
    let n2 = n.clone();
    println!("{}", n.ptr_eq(&n2));
    let d: Weak<u8> = Default::default();
    println!("{:?}", d.upgrade());

    // tree with parent pointers
    let leaf = Rc::new(Node { name: "leaf".to_string(), parent: RefCell::new(Weak::new()), kids: RefCell::new(vec![]) });
    println!("leaf parent = {:?}", leaf.parent.borrow().upgrade().map(|p| p.name.clone()));
    {
        let branch = Rc::new(Node { name: "branch".to_string(), parent: RefCell::new(Weak::new()), kids: RefCell::new(vec![Rc::clone(&leaf)]) });
        *leaf.parent.borrow_mut() = Rc::downgrade(&branch);
        println!("leaf parent = {:?}", leaf.parent.borrow().upgrade().map(|p| p.name.clone()));
        println!("branch strong={} weak={}", Rc::strong_count(&branch), Rc::weak_count(&branch));
        println!("leaf strong={} weak={}", Rc::strong_count(&leaf), Rc::weak_count(&leaf));
        println!("kids {}", branch.kids.borrow().len());
    }
    println!("leaf parent = {:?}", leaf.parent.borrow().upgrade().map(|p| p.name.clone()));
    println!("leaf strong={} weak={}", Rc::strong_count(&leaf), Rc::weak_count(&leaf));

    // the value drops with the last strong one, though a weak one remains
    let l = Rc::new(Loud(1));
    let lw = Rc::downgrade(&l);
    println!("before");
    drop(l);
    println!("after {}", lw.upgrade().is_none());
    drop(lw);

    // unsized
    let s: Rc<dyn Speak> = Rc::new(Loud(2));
    let sw: Weak<dyn Speak> = Rc::downgrade(&s);
    println!("{}", sw.upgrade().unwrap().say());
    drop(s);
    println!("{}", sw.upgrade().is_none());
    let t: Rc<str> = Rc::from("text");
    let tw = Rc::downgrade(&t);
    println!("{:?}", tw.upgrade());
    let sl: Rc<[u32]> = Rc::from(vec![1, 2, 3]);
    let slw = Rc::downgrade(&sl);
    println!("{:?} {}", slw.upgrade(), slw.strong_count());

    // get_mut / make_mut / try_unwrap with weak ones
    let mut g = Rc::new(10);
    let gw = Rc::downgrade(&g);
    println!("{:?}", Rc::get_mut(&mut g));
    *Rc::make_mut(&mut g) += 1;
    println!("{} {:?}", g, gw.upgrade());
    let gw2 = Rc::downgrade(&g);
    println!("{:?} {:?}", Rc::try_unwrap(g), gw2.upgrade());
    let mut h = Rc::new(20);
    println!("{:?}", Rc::get_mut(&mut h));
    let h2 = h.clone();
    *Rc::make_mut(&mut h) += 1;
    println!("{} {}", h, h2);

    // a value that holds a weak pointer to itself
    struct Me {
        me: RefCell<Weak<Me>>,
        id: u32,
    }
    impl Drop for Me {
        fn drop(&mut self) {
            println!("me {} gone, self upgrade {}", self.id, self.me.borrow().upgrade().is_some());
        }
    }
    let m = Rc::new(Me { me: RefCell::new(Weak::new()), id: 7 });
    *m.me.borrow_mut() = Rc::downgrade(&m);
    println!("{} {}", m.me.borrow().upgrade().unwrap().id, Rc::weak_count(&m));
    drop(m);
    println!("end");
}
