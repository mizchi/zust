// `x.borrow()` of an `Rc<RefCell<T>>` in a module that does not import std's Borrow, beside another module that does
// (env_logger's `writer.print(&self.buf.borrow())` beside regex-automata's `use core::borrow::Borrow;`): the
// RefCell's borrow through the Rc, as rustc's, where Borrow is not in scope ("the trait bound
// `Rc<RefCell<Buffer>>: Borrow<Buffer>` is not satisfied" before). Where it is imported, a module's or a block's,
// it is std's Borrow
mod a {
    use core::borrow::Borrow;
    pub fn len<K: Borrow<str>>(k: K) -> usize {
        k.borrow().len()
    }
    pub fn as_str(s: &String) -> &str {
        s.borrow()
    }
}

mod b {
    use std::cell::RefCell;
    use std::rc::Rc;

    pub struct Buffer(pub Vec<u8>);
    pub struct Writer;

    impl Writer {
        pub fn print(&self, b: &Buffer) -> usize {
            b.0.len()
        }
    }

    pub struct Formatter {
        pub buf: Rc<RefCell<Buffer>>,
    }

    impl Formatter {
        pub fn print(&self, writer: &Writer) -> usize {
            writer.print(&self.buf.borrow())
        }
    }

    pub fn in_block(s: &String) -> usize {
        use std::borrow::Borrow;
        let t: &str = s.borrow();
        t.len()
    }
}

fn main() {
    let f = b::Formatter { buf: std::rc::Rc::new(std::cell::RefCell::new(b::Buffer(vec![1, 2]))) };
    let s = String::from("abcd");
    println!("{} {} {} {}", f.print(&b::Writer), a::len(String::from("abc")), a::as_str(&s), b::in_block(&s));
}
