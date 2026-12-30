// `for` over a sequence's iterator with `rev`, `enumerate`, `copied` and `cloned` in every order, more than once too:
// the numbers are of the order in which `enumerate` was called.
fn by_ref(words: &[String]) -> Vec<String> {
    let mut out = vec![];
    for (i, w) in words.iter().rev().enumerate() {
        out.push(format!("{i}{w}"));
    }
    for (i, w) in words.iter().enumerate().rev() {
        out.push(format!("{i}{w}"));
    }
    for (i, w) in words.iter().rev().enumerate().rev() {
        out.push(format!("{i}{w}"));
    }
    for (i, w) in words.iter().rev().cloned().enumerate() {
        out.push(format!("{i}{}", w + "!"));
    }
    for (i, w) in words.iter().cloned().rev().enumerate().rev() {
        out.push(format!("{i}{}", w + "?"));
    }
    for w in words.iter().rev().rev().cloned() {
        out.push(w);
    }
    for w in words.into_iter().cloned() {
        out.push(w);
    }
    for (i, (j, w)) in words.iter().enumerate().rev().enumerate() {
        out.push(format!("{i}{j}{w}"));
    }
    for (i, (j, w)) in words.iter().rev().enumerate().enumerate().rev() {
        out.push(format!("{i}{j}{w}"));
    }
    out
}

struct Row {
    cells: Vec<u16>,
}
struct Table {
    rows: Vec<Row>,
}
impl Table {
    fn rows(&self) -> &Vec<Row> {
        &self.rows
    }
}

fn main() {
    println!("{:?}", by_ref(&["a".to_string(), "b".to_string(), "c".to_string()]));

    let a = [10u8, 20, 30];
    let mut out = vec![];
    for (i, x) in a.iter().copied().rev().enumerate() {
        out.push((i, x));
    }
    for (i, x) in a.iter().rev().copied().enumerate().rev() {
        out.push((i, x));
    }
    for (i, x) in IntoIterator::into_iter(a).enumerate() {
        out.push((i, x));
    }
    println!("{out:?}");

    let mut v = vec![1u32, 2, 3];
    for (i, x) in v.iter_mut().rev().enumerate() {
        *x += 10 * i as u32;
    }
    for (i, x) in v.iter_mut().enumerate().rev() {
        *x += 100 * i as u32;
    }
    println!("{v:?}");
    let mut last = 0;
    for (i, x) in v.into_iter().rev().enumerate() {
        last += x * i as u32;
    }
    println!("{last}");

    for (i, n) in (5..8).rev().enumerate() {
        print!("{i}:{n} ");
    }
    for (i, n) in (5..8).enumerate().rev() {
        print!("{i}:{n} ");
    }
    for (i, (j, n)) in (5..8).enumerate().enumerate() {
        print!("{i}:{j}:{n} ");
    }
    for (i, (j, n)) in (5u8..=7).rev().enumerate().rev().enumerate() {
        print!("{i}:{j}:{n} ");
    }
    println!();

    let t = Table { rows: vec![Row { cells: vec![1, 2] }, Row { cells: vec![3] }] };
    let mut widths = vec![0; 3];
    for (y, row) in t.rows().iter().enumerate() {
        for (x, cell) in row.cells.iter().enumerate().rev() {
            widths[x + y] += *cell;
        }
    }
    println!("{widths:?}");
}
