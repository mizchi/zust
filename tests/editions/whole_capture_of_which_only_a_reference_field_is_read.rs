// Edition 2018: a closure captures `frames` whole, and only the `&'c Unit` it holds is read through.
trait Reader: Clone {}
#[derive(Clone, Copy, Debug)]
struct Es<'a>(&'a [u8]);
impl<'a> Reader for Es<'a> {}
#[derive(Debug)]
struct Fun<R> {
    name: Option<R>,
    line: u32,
    inl: Vec<Fun<R>>,
}
#[derive(Debug)]
struct Unit {
    lang: Option<u8>,
}
#[derive(Debug)]
struct Loc<'a> {
    file: Option<&'a str>,
    line: u32,
}
#[derive(Debug)]
struct FnName<R> {
    name: R,
    lang: Option<u8>,
}
#[derive(Debug)]
struct Frame<'c, R> {
    f: Option<FnName<R>>,
    loc: Option<Loc<'c>>,
}
struct Frames<'c, R: Reader> {
    unit: &'c Unit,
    function: &'c Fun<R>,
    inl: std::iter::Rev<std::vec::IntoIter<&'c Fun<R>>>,
    next: Option<Loc<'c>>,
}
enum State<'c, R: Reader> {
    Empty,
    Loc(Option<Loc<'c>>),
    Frames(Frames<'c, R>),
}
struct It<'c, R: Reader>(State<'c, R>);
impl<'c, R: Reader> It<'c, R> {
    fn next(&mut self) -> Result<Option<Frame<'c, R>>, ()> {
        let frames = match &mut self.0 {
            State::Empty => return Ok(None),
            State::Loc(l) => {
                let l = l.take();
                self.0 = State::Empty;
                return Ok(Some(Frame { f: None, loc: l }));
            }
            State::Frames(f) => f,
        };
        let loc = frames.next.take();
        let func = match frames.inl.next() {
            Some(f) => f,
            None => {
                let frame = Frame {
                    f: frames.function.name.clone().map(|name| FnName {
                        name,
                        lang: frames.unit.lang,
                    }),
                    loc,
                };
                self.0 = State::Empty;
                return Ok(Some(frame));
            }
        };
        let mut next = Loc {
            file: None,
            line: func.line,
        };
        if func.line > 3 {
            next.file = Some("x");
        }
        frames.next = Some(next);
        Ok(Some(Frame {
            f: func.name.clone().map(|name| FnName {
                name,
                lang: frames.unit.lang,
            }),
            loc,
        }))
    }
}
fn main() {
    let b = [1u8, 2];
    let u = Unit { lang: Some(3) };
    let f = Fun {
        name: Some(Es(&b)),
        line: 1,
        inl: vec![Fun {
            name: Some(Es(&b[1..])),
            line: 5,
            inl: vec![],
        }],
    };
    let mut it = It(State::Frames(Frames {
        unit: &u,
        function: &f,
        inl: f.inl.iter().collect::<Vec<_>>().into_iter().rev(),
        next: None,
    }));
    while let Ok(Some(x)) = it.next() {
        println!("{x:?}");
    }
    let mut l: It<Es> = It(State::Loc(Some(Loc { file: None, line: 2 })));
    println!("{:?}", l.next());
}
