struct Header<R>(R);

impl<R: Clone> Header<R> {
    fn parse(input: &mut R, _other: Option<R>) -> Result<Header<R>, ()> {
        Ok(Header(input.clone()))
    }
}

struct Program<R> {
    header: Header<R>,
}

struct DebugLine<R>(R);

impl<R: Clone> DebugLine<R> {
    fn program(&self, other: Option<R>) -> Result<Program<R>, ()> {
        let input = &mut self.0.clone();
        let header = Header::parse(input, other)?;
        Ok(Program { header })
    }
}

fn main() {
    let text = String::from("ok");
    assert_eq!(DebugLine(text.as_str()).program(None).unwrap().header.0, "ok");
}
