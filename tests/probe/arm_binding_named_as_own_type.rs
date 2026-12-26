// icu_locale_core's enum_keyword!: a match arm binds a name that is the module's own enum's,
// `CalendarAlgorithm::Hijri(HijriAlgorithm) => { if let Some(v2) = HijriAlgorithm { .. } }`, beside another module's
// type of that name, which makes zustc rename the module's items. The pattern's binding and its uses in the arm are
// the same name
mod keywords {
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum HijriAlgorithm {
        Umalqura,
        Civil,
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub enum CalendarAlgorithm {
        Gregory,
        Hijri(Option<HijriAlgorithm>),
    }
    pub fn tag(input: CalendarAlgorithm) -> u8 {
        let f;
        let mut s = None;
        match input {
            #[allow(non_snake_case)]
            CalendarAlgorithm::Gregory => {
                f = 1;
            }
            #[allow(non_snake_case)]
            CalendarAlgorithm::Hijri(HijriAlgorithm) => {
                f = 2;
                if let Some(v2) = HijriAlgorithm {
                    match v2 {
                        HijriAlgorithm::Umalqura => s = Some(10),
                        HijriAlgorithm::Civil => s = Some(20),
                    }
                }
            }
        }
        f + s.unwrap_or(0)
    }
}
mod other {
    pub enum HijriAlgorithm {
        X,
    }
}
use keywords::{tag, CalendarAlgorithm, HijriAlgorithm};
fn main() {
    let _ = other::HijriAlgorithm::X;
    println!("{} {} {}", tag(CalendarAlgorithm::Gregory), tag(CalendarAlgorithm::Hijri(Some(HijriAlgorithm::Civil))), tag(CalendarAlgorithm::Hijri(None)));
}
