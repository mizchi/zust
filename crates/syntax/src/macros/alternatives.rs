//! Keep both paths when a repetition starts with the literal that follows it.
//! A nested matcher cannot choose its length until the outer suffix matches.
//! Only token matchers participate here. Parsed fragments have commit rules
//! and follow sets handled by match_prefix.
use super::*;

pub(super) fn overlaps(pattern: &[Pt]) -> bool {
    pattern.iter().enumerate().any(|(i, part)| {
        let Pt::Rep(inner, _, _, _) = part else { return false };
        matches!((inner.first(), pattern.get(i + 1)), (Some(Pt::Tok(a)), Some(Pt::Tok(b))) if same_tok(a, b))
            || overlaps(inner)
    })
}

enum Step<'a> {
    Literal(&'a TokenTree),
    Fragment(&'a str, &'a str),
    Split(usize),
    Jump(usize),
    Init(Vec<String>),
    Enter,
    Leave,
}

fn compile<'a>(pattern: &'a [Pt], steps: &mut Vec<Step<'a>>) -> Option<()> {
    for part in pattern {
        match part {
            Pt::Tok(token) => steps.push(Step::Literal(token)),
            Pt::Var(name, kind, _) if matches!(kind.as_str(), "ident" | "tt" | "literal" | "lifetime") => {
                steps.push(Step::Fragment(name, kind));
            }
            Pt::Rep(inner, separator, op, _) => {
                // A required first token ensures every back edge makes progress.
                if !matches!(inner.first(), Some(Pt::Tok(_) | Pt::Var(..))) { return None; }
                let mut names = Vec::new();
                collect_vars(inner, &mut names);
                steps.push(Step::Init(names));
                let start = steps.len();
                if *op != '+' { steps.push(Step::Split(0)); }
                let enter = steps.len();
                steps.push(Step::Enter);
                compile(inner, steps)?;
                steps.push(Step::Leave);
                if *op != '?' {
                    let again = steps.len();
                    steps.push(Step::Split(0));
                    if let Some(sep) = separator {
                        steps.push(Step::Literal(sep));
                        if matches!(sep, TokenTree::Punct(p) if p.spacing() == Spacing::Joint) {
                            steps.push(Step::Literal(sep));
                        }
                    }
                    steps.push(Step::Jump(enter));
                    steps[again] = Step::Split(steps.len());
                }
                if *op != '+' { steps[start] = Step::Split(steps.len()); }
            }
            _ => return None,
        }
    }
    Some(())
}

/// None leaves the rule to the ordinary fragment parser. For token matchers,
/// two visits to a state suffice to distinguish a unique parse from ambiguity.
/// Save capture actions as back pointers, then replay just the winning parse.
pub(super) fn matches(
    pattern: &[Pt], tokens: &[TokenTree], bindings: &mut HashMap<String, Bind>, edition: u16,
) -> Option<bool> {
    let mut steps = Vec::new();
    compile(pattern, &mut steps)?;
    let mut visits = HashMap::default();
    let mut todo = vec![(0usize, 0usize, None)];
    let mut history = Vec::new();
    let mut winner = None;
    let mut transitions = vec![0u8; tokens.len()];
    while let Some((pc, offset, previous)) = todo.pop() {
        let count = visits.entry((pc, offset)).or_insert(0u8);
        if *count == 2 { continue; }
        *count += 1;
        let Some(step) = steps.get(pc) else {
            if offset == tokens.len() && winner.replace(previous).is_some() {
                FRAG_FATAL.with(|c| c.set(Some("multiple parses")));
                return Some(false);
            }
            continue;
        };
        let mut next = offset;
        match step {
            Step::Split(skip) => todo.push((*skip, offset, previous)),
            Step::Jump(to) => {
                todo.push((*to, offset, previous));
                continue;
            }
            Step::Literal(token) => {
                if !tokens.get(offset).is_some_and(|t| same_tok(token, t)) { continue; }
                next += 1;
            }
            Step::Fragment(_, kind) => {
                let Some((length, _)) = take_frag(&tokens[offset..], kind, None, edition) else { continue };
                next += length;
            }
            _ => {}
        }
        if next > offset {
            let fragment = matches!(step, Step::Fragment(..));
            if transitions[offset] == 2 || fragment && transitions[offset] == 1 {
                FRAG_FATAL.with(|c| c.set(Some("local ambiguity")));
                return Some(false);
            }
            transitions[offset] = if fragment { 2 } else { 1 };
        }
        let trace = if matches!(step, Step::Split(_) | Step::Literal(_)) {
            previous
        } else {
            history.push((pc, offset, next, previous));
            Some(history.len() - 1)
        };
        todo.push((pc + 1, next, trace));
    }
    let Some(mut trace) = winner else { return Some(false) };
    let mut path = Vec::new();
    while let Some(index) = trace {
        let (pc, start, end, previous) = history[index];
        path.push((pc, start, end));
        trace = previous;
    }
    let mut parents = Vec::new();
    let mut frame = HashMap::default();
    for (pc, start, end) in path.into_iter().rev() {
        match &steps[pc] {
            Step::Fragment(name, kind) => {
                let origin = match *kind {
                    "ident" => FragmentOrigin::PathOrIdent,
                    "tt" => FragmentOrigin::Raw,
                    _ => FragmentOrigin::Parsed,
                };
                frame.insert((*name).to_owned(), Bind::One(tokens[start..end].to_vec(), false, false, origin));
            }
            Step::Init(names) => {
                for name in names { frame.insert(name.clone(), Bind::Many(Vec::new())); }
            }
            Step::Enter => parents.push(std::mem::take(&mut frame)),
            Step::Leave => {
                let mut outer = parents.pop()?;
                for (name, value) in frame {
                    let Bind::Many(items) = outer.get_mut(&name)? else { return None };
                    items.push(value);
                }
                frame = outer;
            }
            _ => unreachable!(),
        }
    }
    bindings.extend(frame);
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::super::{expand, expand_reference};

    #[test]
    fn nested_prefix_leaves_the_outer_suffix_and_keeps_captures() {
        let src = r#"
            macro_rules! m { ($( @ $i:ident $(, a)? , a ),* , a) => { ($($i),*) }; }
            fn main() { m!(@ x, a, a, @ y, a, a); }
        "#;
        for result in [expand(src), expand_reference(src)] {
            let text = result.unwrap().unwrap();
            assert!(text.split_whitespace().collect::<String>().contains("(x,y)"), "{text}");
        }
    }

    #[test]
    fn distinguish_local_ambiguity_from_two_complete_parses() {
        let pattern = "macro_rules! m { ($(, a)? , a $(, a)? , a) => { 1 }; ($($t:tt)*) => { 2 }; }";
        for expand in [expand, expand_reference] {
            for input in [", a, a", ", a, a, a, a"] {
                let text = expand(&format!("{pattern} fn main() {{ m!({input}); }}")).unwrap().unwrap();
                assert!(text.contains('1'), "{text}");
            }
            let err = expand(&format!("{pattern} fn main() {{ m!(, a, a, a); }}")).unwrap_err();
            assert!(err.contains("ambiguity: multiple successful parses"), "{err}");
            let err = expand("macro_rules! m { ($(, a)? , $x:ident) => { 1 }; } fn main() { m!(, a, b); }").unwrap_err();
            assert!(err.contains("local ambiguity when calling macro `m`"), "{err}");
        }
    }
}
