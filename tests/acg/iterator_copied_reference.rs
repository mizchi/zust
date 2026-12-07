struct Variant(u8);

struct State<'a> {
    variants: Vec<&'a Variant>,
    selected: Option<&'a Variant>,
    weights: Vec<u8>,
    states: Vec<State<'a>>,
}

impl<'a> State<'a> {
    fn one(variant: &'a Variant, weight: u8) -> Result<State<'a>, ()> {
        Ok(State {
            variants: vec![],
            selected: Some(variant),
            weights: vec![weight],
            states: vec![],
        })
    }
}

fn build(input: &[Variant], use_variants: bool) -> Result<State<'_>, ()> {
    let variants: Vec<_> = input.iter().collect();
    let weights = vec![1, 2];
    let states: Result<Vec<_>, ()> = if use_variants {
        variants
            .iter()
            .zip(weights.iter().cloned())
            .map(|(variant, weight)| State::one(variant, weight))
            .collect()
    } else {
        Ok(vec![])
    };
    Ok(State {
        variants,
        selected: None,
        weights,
        states: states?,
    })
}

fn split(value: &u8) -> (Vec<&u8>, Vec<&u8>) {
    let refs = vec![value];
    let values = refs.iter().map(|x| *x).collect();
    (refs, values)
}

fn main() {
    let input = [Variant(7), Variant(9)];
    let state = build(&input, true).unwrap();
    let (refs, values) = split(&13);
    println!(
        "{} {} {} {} {}",
        state.variants[1].0,
        state.states[0].selected.unwrap().0,
        state.weights[1],
        refs[0],
        values[0]
    );
}
