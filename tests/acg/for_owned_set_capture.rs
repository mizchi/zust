use std::collections::BTreeSet;

fn main() {
    let mut bounds = BTreeSet::new();
    bounds.insert((0u8, 1u8));
    bounds.insert((1u8, 2u8));

    let display = Some(bounds);
    let mut implied: BTreeSet<(u8, u8)> = BTreeSet::new();
    let body = if let Some(original) = &display {
        implied.clone_from(original);
        Some(42usize)
    } else {
        None
    };
    let result = body.map(|mut total| {
        for (id, bound) in implied {
            total += id as usize + bound as usize;
        }
        total
    });
    println!("{result:?}");
}
