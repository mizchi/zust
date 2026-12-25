type FilterVec<T> = Vec<T>;
struct MatchSet<T> {
    field_matches: FilterVec<T>,
    level: u32,
}
type Matcher = MatchSet<u32>;
type Span = MatchSet<i32>;
fn make(xs: &[u32]) -> Option<Matcher> {
    let field_matches = xs.iter().filter_map(|x| Some(*x)).collect();
    if xs.len() == 1 {
        Some(Matcher {
            field_matches,
            level: 1,
        })
    } else if !field_matches.is_empty() {
        Some(Matcher {
            field_matches,
            level: 2,
        })
    } else {
        None
    }
}
impl Matcher {
    fn other(&self) -> Span {
        let field_matches = self.field_matches.iter().map(|m| *m as i32).collect();
        Span {
            field_matches,
            level: self.level,
        }
    }
}
fn main() {
    let m = make(&[1, 2]).unwrap().other();
    println!("{} {}", m.field_matches[0], m.level);
}
