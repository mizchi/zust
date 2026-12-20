// A `for` loop's iterator over `v.iter()` / `&v` is used by the next turn's `next()`: a body that changes v and then
// leaves the loop (`break`, a labeled `break` of an outer loop, `return`) conflicts with nothing, as rustc's NLL
// sees it (unicode-bidi's `for (i, e) in stack.iter().enumerate().rev() { if .. { stack.truncate(i); break; } }`)
fn pop_through(stack: &mut Vec<(char, usize)>, open: char) -> Option<usize> {
    for (stack_index, element) in stack.iter().enumerate().rev() {
        if element.0 == open {
            let at = element.1;
            stack.truncate(stack_index);
            return Some(at);
        }
    }
    None
}

fn main() {
    let mut stack: Vec<(char, usize)> = vec![('(', 0), ('[', 1), ('(', 2), ('{', 3)];
    let mut pairs = vec![];
    for close in [')', ']'] {
        let open = if close == ')' { '(' } else { '[' };
        for (stack_index, element) in stack.iter().enumerate().rev() {
            if element.0 == open {
                pairs.push((element.1, close));
                stack.truncate(stack_index);
                break;
            }
        }
    }
    println!("{:?} {:?}", pairs, stack);

    let mut v = vec![1, 2, 3, 4];
    for x in &v {
        if *x == 3 {
            v.push(10);
            break;
        }
    }
    println!("{:?}", v);

    let mut grid = vec![vec![1, 2], vec![3, 4]];
    'outer: for row in grid.iter() {
        for &cell in row.iter() {
            if cell == 3 {
                grid.clear();
                break 'outer;
            }
        }
    }
    println!("{:?}", grid);

    let mut s = vec![('(', 7), ('[', 8)];
    println!("{:?} {:?} {:?}", pop_through(&mut s, '['), pop_through(&mut s, '{'), s);
}
