// (#829 review) `Weak` by a brace-first import, and through a module brought by a braced list (`use std::{rc};`)
use {std::sync::{Arc, Weak}, std::process::Command};
use std::{rc};
struct Node { up: Option<rc::Weak<Node>>, peers: Vec<Weak<u8>> }
fn main() {
    let a = Arc::new(3u8);
    let w: Weak<u8> = Arc::downgrade(&a);
    let r = rc::Rc::new(Node { up: None, peers: vec![w.clone()] });
    let rw: rc::Weak<Node> = rc::Rc::downgrade(&r);
    println!("{:?} {} {}", w.upgrade(), rw.upgrade().unwrap().peers.len(), r.up.is_none());
    let _ = Command::new("true").status().unwrap().success();
}
