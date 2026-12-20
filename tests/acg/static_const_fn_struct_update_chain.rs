// Statics built by chains of const fns that each return the receiver with one field changed by struct update syntax
// (jiff's `DateTimeParser::new().subsecond(..).colon(..)` builders): bool, enum and integer fields, the chain in a
// static, in an associated constant and in a static of a struct holding the builder
#[derive(Debug, Clone, Copy)]
enum Colon {
    Optional,
    Required,
    Absent,
}

#[derive(Debug, Clone, Copy)]
struct Parser {
    zulu: bool,
    require_minute: bool,
    subminute: bool,
    subsecond: bool,
    colon: Colon,
    width: u8,
}

impl Parser {
    const DEFAULT: Parser = Parser::new().zulu(false).colon(Colon::Required);

    const fn new() -> Parser {
        Parser { zulu: true, require_minute: false, subminute: true, subsecond: true, colon: Colon::Optional, width: 2 }
    }
    const fn zulu(self, yes: bool) -> Parser {
        Parser { zulu: yes, ..self }
    }
    const fn require_minute(self, yes: bool) -> Parser {
        Parser { require_minute: yes, ..self }
    }
    const fn subminute(self, yes: bool) -> Parser {
        Parser { subminute: yes, ..self }
    }
    const fn subsecond(self, yes: bool) -> Parser {
        Parser { subsecond: yes, ..self }
    }
    const fn colon(self, colon: Colon) -> Parser {
        Parser { colon, ..self }
    }
    const fn width(self, width: u8) -> Parser {
        Parser { width, ..self }
    }
}

struct Printer {
    parser: Parser,
    name: &'static str,
}

static P: Parser = Parser::new().colon(Colon::Absent).subsecond(false);
static Q: Parser = Parser::new().require_minute(true).subminute(false).width(4).zulu(false);
static R: Printer = Printer { parser: Parser::new().colon(Colon::Required).subsecond(false), name: "offset" };

fn main() {
    println!("{:?}", P);
    println!("{:?}", Q);
    println!("{:?}", Parser::DEFAULT);
    println!("{} {:?}", R.name, R.parser);
    println!("{:?}", Parser::new().width(9));
}
