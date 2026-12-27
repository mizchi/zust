#[derive(Clone, Debug)]
struct Node(i32);
#[derive(Clone)]
struct Param {
    ty: Box<Node>,
}
#[derive(Clone)]
enum Arg {
    Typed(Param),
    Other,
}
#[derive(Clone)]
struct Signature {
    args: Vec<Arg>,
}

fn inspect(sig: &Signature) {
    let boxes: Vec<_> = sig
        .clone()
        .args
        .iter()
        .filter_map(|arg| match arg {
            Arg::Typed(p) => Some(p.ty.clone()),
            Arg::Other => None,
        })
        .collect();
    let nodes: Vec<_> = sig
        .args
        .iter()
        .filter_map(|arg| match arg {
            Arg::Typed(p) => Some(p.ty.as_ref().clone()),
            Arg::Other => None,
        })
        .collect();
    let mut copied = Box::clone(&boxes[0]);
    copied.as_mut().0 += 1;
    println!("{} {} {}", boxes[0].0, nodes[0].0, copied.0);
}

#[derive(Clone)]
struct WithMethod(i32);
impl WithMethod {
    fn clone(&self) -> i32 {
        self.0 + 1
    }
}
fn main() {
    inspect(&Signature {
        args: vec![
            Arg::Typed(Param {
                ty: Box::new(Node(7)),
            }),
            Arg::Other,
        ],
    });
    let b = Box::new(WithMethod(42));
    println!("{} {}", b.clone().0, (*b).clone());
}
