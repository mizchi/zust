// `stack.extend(sequence)` of a `sequence: &mut Vec<Value>` into a `Vec<&mut Value>`: IntoIterator of a `&mut Vec<T>`
// yields `&mut T`, its iter_mut (serde_yaml's `Value::apply_merge`). "expected `&mut Value`, found `&Value`" in the
// prelude's Vec::extend before, and a Vec whose element was only known from such an extend was a Vec<i32>.
enum Value {
    Num(i64),
    Seq(Vec<Value>),
}

fn bump_all(root: &mut Value) -> i64 {
    let mut stack = Vec::new();
    stack.push(root);
    let mut sum = 0;
    while let Some(node) = stack.pop() {
        match node {
            Value::Seq(sequence) => stack.extend(sequence),
            Value::Num(x) => {
                *x += 1;
                sum += *x;
            }
        }
    }
    sum
}

fn main() {
    let mut v = Value::Seq(vec![Value::Num(1), Value::Seq(vec![Value::Num(2), Value::Num(3)])]);
    println!("{}", bump_all(&mut v));
    println!("{}", bump_all(&mut v));
    let mut w = vec![1, 2];
    let mut refs = Vec::new();
    refs.extend(&mut w);
    for r in refs {
        *r += 10;
    }
    let mut cells: Vec<&mut i32> = Vec::new();
    let arr = &mut [7, 8][..];
    cells.extend(arr);
    *cells[1] += 1;
    let mut more = vec![5];
    let mut firsts: Vec<&mut i32> = Vec::new();
    firsts.extend(&mut more);
    *firsts[0] *= 2;
    let mut copied = vec![0];
    copied.extend(&w);
    println!("{:?} {:?} {:?}", w, more, copied);
}
