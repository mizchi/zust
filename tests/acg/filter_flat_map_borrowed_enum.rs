enum Predicate {
    Type(u32),
    Other,
}

struct Clause {
    predicates: Vec<Predicate>,
}

fn main() {
    let clause = Some(Clause { predicates: vec![Predicate::Type(42), Predicate::Other] });
    let predicates = clause
        .iter()
        .flat_map(|clause| clause.predicates.iter())
        .filter(|predicate| matches!(predicate, Predicate::Type(_)))
        .collect::<Vec<_>>();
    println!("{}", predicates.len());
}
