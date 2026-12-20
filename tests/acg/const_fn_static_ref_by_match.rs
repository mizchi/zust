// A const fn returning `&'static` by matching an enum argument (jiff's `Designators::new` of its friendly
// printer): each arm a reference to a struct literal of associated constants or array literals, read by statics
// through another const fn, by a const and at run time
#[derive(Clone, Copy, Debug)]
enum Designator { Verbose, Short, Compact }
#[derive(Debug)]
struct Designators { singular: [&'static str; 3], plural: [&'static str; 3] }
impl Designators {
    const VERBOSE_SINGULAR: [&'static str; 3] = ["second", "minute", "hour"];
    const VERBOSE_PLURAL: [&'static str; 3] = ["seconds", "minutes", "hours"];
    const COMPACT: [&'static str; 3] = ["s", "m", "h"];
    const fn new(config: Designator) -> &'static Designators {
        match config {
            Designator::Verbose => &Designators { singular: Designators::VERBOSE_SINGULAR, plural: Designators::VERBOSE_PLURAL },
            Designator::Short => &Designators { singular: ["sec", "min", "hr"], plural: ["secs", "mins", "hrs"] },
            Designator::Compact => &Designators { singular: Designators::COMPACT, plural: Designators::COMPACT },
        }
    }
    fn get(&self, i: usize, plural: bool) -> &'static str { if plural { self.plural[i] } else { self.singular[i] } }
}
#[derive(Debug)]
struct Printer { designators: &'static Designators, hms: bool, pad: Option<u8> }
impl Printer {
    const fn new() -> Printer { Printer { designators: Designators::new(Designator::Compact), hms: false, pad: None } }
    const fn verbose() -> Printer { Printer { designators: Designators::new(Designator::Verbose), hms: true, pad: Some(2) } }
}
static DEFAULT: Printer = Printer::new();
static VERBOSE: Printer = Printer::verbose();
const SHORT: &Designators = Designators::new(Designator::Short);
fn main() {
    println!("{:?}", DEFAULT);
    println!("{:?}", VERBOSE);
    println!("{} {} {}", DEFAULT.designators.get(1, false), VERBOSE.designators.get(2, true), SHORT.get(0, true));
    let p = Printer::new();
    println!("{}", p.designators.get(2, false));
}
