pub trait Algorithm: Sync {
    fn code(&self) -> u32;
}

struct Sample(u32);

impl Algorithm for Sample {
    fn code(&self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Scheme {
    One,
    Two,
}

struct Supported {
    mapping: &'static [(Scheme, &'static [&'static dyn Algorithm])],
}

impl Supported {
    fn convert(&self, scheme: Scheme) -> Result<&[&'static dyn Algorithm], ()> {
        self.mapping.iter()
            .filter_map(|item| if item.0 == scheme { Some(item.1) } else { None })
            .next()
            .ok_or_else(|| ())
    }
}

static SAMPLE: Sample = Sample(17);
static ALGORITHMS: [&dyn Algorithm; 1] = [&SAMPLE];
static MAPPING: [(Scheme, &[&dyn Algorithm]); 1] = [(Scheme::One, &ALGORITHMS)];

fn main() {
    let supported = Supported { mapping: &MAPPING };
    assert_eq!(supported.convert(Scheme::One).unwrap()[0].code(), 17);
    assert!(supported.convert(Scheme::Two).is_err());
}
