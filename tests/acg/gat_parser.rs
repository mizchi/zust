// nom 8's `parse` through `process::<OutputM<..>>`, over `(I, <OM::Output as Mode>::Output<O>)` results

// A mode that builds the output or only checks: many, recognize and map
mod mode_of_a_combinator {
    use std::marker::PhantomData;
    trait Mode {
        type Output<T>;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T>;
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U>;
        fn combine<T, U, V, F: FnOnce(T, U) -> V>(x: Self::Output<T>, y: Self::Output<U>, f: F) -> Self::Output<V>;
    }
    struct Emit;
    impl Mode for Emit {
        type Output<T> = T;
        fn bind<T, F: FnOnce() -> T>(f: F) -> T {
            f()
        }
        fn map<T, U, F: FnOnce(T) -> U>(x: T, f: F) -> U {
            f(x)
        }
        fn combine<T, U, V, F: FnOnce(T, U) -> V>(x: T, y: U, f: F) -> V {
            f(x, y)
        }
    }
    struct Check;
    impl Mode for Check {
        type Output<T> = ();
        fn bind<T, F: FnOnce() -> T>(_: F) -> Self::Output<T> {}
        fn map<T, U, F: FnOnce(T) -> U>(_: Self::Output<T>, _: F) -> Self::Output<U> {}
        fn combine<T, U, V, F: FnOnce(T, U) -> V>(_: Self::Output<T>, _: Self::Output<U>, _: F) -> Self::Output<V> {}
    }
    type PResult<M, I, O> = Result<(I, <M as Mode>::Output<O>), u8>;
    trait Parser<I> {
        type Output;
        fn process<M: Mode>(&mut self, i: I) -> PResult<M, I, Self::Output>;
        fn parse(&mut self, i: I) -> Result<(I, Self::Output), u8> {
            self.process::<Emit>(i)
        }
    }
    struct Digit;
    impl<'a> Parser<&'a str> for Digit {
        type Output = u32;
        fn process<M: Mode>(&mut self, i: &'a str) -> PResult<M, &'a str, u32> {
            match i.bytes().next() {
                Some(b @ b'0'..=b'9') => Ok((&i[1..], M::bind(|| (b - b'0') as u32))),
                _ => Err(1),
            }
        }
    }
    struct Many<F>(F);
    impl<I: Clone, F: Parser<I>> Parser<I> for Many<F> {
        type Output = Vec<F::Output>;
        fn process<M: Mode>(&mut self, mut i: I) -> PResult<M, I, Self::Output> {
            let mut res = M::bind(Vec::new);
            loop {
                match self.0.process::<M>(i.clone()) {
                    Err(_) => return Ok((i, res)),
                    Ok((i1, o)) => {
                        res = M::combine(res, o, |mut res, o| {
                            res.push(o);
                            res
                        });
                        i = i1;
                    }
                }
            }
        }
    }
    struct Recognize<F>(F);
    impl<'a, F: Parser<&'a str>> Parser<&'a str> for Recognize<F> {
        type Output = &'a str;
        fn process<M: Mode>(&mut self, i: &'a str) -> PResult<M, &'a str, &'a str> {
            let (i1, _) = self.0.process::<Check>(i)?;
            Ok((i1, M::bind(|| &i[..i.len() - i1.len()])))
        }
    }
    struct Map<F, G>(F, G);
    impl<I, O2, F: Parser<I>, G: FnMut(F::Output) -> O2> Parser<I> for Map<F, G> {
        type Output = O2;
        fn process<M: Mode>(&mut self, i: I) -> PResult<M, I, O2> {
            let (i, o) = self.0.process::<M>(i)?;
            Ok((i, M::map(o, |o| (self.1)(o))))
        }
    }
    struct Never<T>(PhantomData<T>);
    pub fn main() {
        println!("{:?}", Many(Digit).parse("123x"));
        println!("{:?}", Recognize(Many(Digit)).parse("123x"));
        println!("{:?}", Recognize(Many(Map(Digit, |x| x + 1))).parse("12x"));
        println!("{:?}", Many(Map(Digit, |x| x + 1)).parse("12x"));
        let _ = Never::<u8>(PhantomData);
    }
}

// `recognize(preceded(opt(chr('-')), digit1))` behind impl Parser
mod recognize_of_optional {
    #[derive(Debug, Clone, PartialEq)]
    pub enum NErr<E> {
        Error(E),
        Failure(E),
    }
    pub type IResult<I, O, E = Er<I>> = Result<(I, O), NErr<E>>;
    #[derive(Debug, Clone, PartialEq)]
    pub struct Er<I> {
        input: I,
        code: u8,
    }
    pub trait ParseError<I>: Sized {
        fn from_kind(input: I, code: u8) -> Self;
    }
    impl<I> ParseError<I> for Er<I> {
        fn from_kind(input: I, code: u8) -> Self {
            Er { input, code }
        }
    }
    pub trait FromExternalError<I, E> {
        fn from_external_error(input: I, code: u8, e: E) -> Self;
    }
    impl<I, E> FromExternalError<I, E> for Er<I> {
        fn from_external_error(input: I, code: u8, _: E) -> Self {
            Er { input, code }
        }
    }
    pub trait Input: Clone + Sized {
        type Item;
        fn len(&self) -> usize;
        fn split(&self, n: usize) -> (Self, Self);
        fn at(&self, n: usize) -> Option<Self::Item>;
    }
    impl<'a> Input for &'a str {
        type Item = char;
        fn len(&self) -> usize {
            str::len(self)
        }
        fn split(&self, n: usize) -> (Self, Self) {
            (&self[n..], &self[..n])
        }
        fn at(&self, n: usize) -> Option<char> {
            self[n..].chars().next()
        }
    }
    pub trait Compare<T> {
        fn starts(&self, t: T) -> bool;
    }
    impl<'a, 'b> Compare<&'b str> for &'a str {
        fn starts(&self, t: &'b str) -> bool {
            self.starts_with(t)
        }
    }
    pub trait AsChar {
        fn ch(self) -> char;
    }
    impl AsChar for char {
        fn ch(self) -> char {
            self
        }
    }
    pub trait Parser<Inp> {
        type Output;
        type Error: ParseError<Inp>;
        fn parse(&mut self, input: Inp) -> IResult<Inp, Self::Output, Self::Error>;
    }
    impl<I, O, E: ParseError<I>, F> Parser<I> for F
    where
        F: FnMut(I) -> IResult<I, O, E>,
    {
        type Output = O;
        type Error = E;
        fn parse(&mut self, i: I) -> IResult<I, O, E> {
            self(i)
        }
    }
    pub struct Preceded<F, G> {
        f: F,
        g: G,
    }
    impl<I, E: ParseError<I>, F: Parser<I, Error = E>, G: Parser<I, Error = E>> Parser<I> for Preceded<F, G> {
        type Output = <G as Parser<I>>::Output;
        type Error = E;
        fn parse(&mut self, i: I) -> IResult<I, Self::Output, E> {
            let (i, _) = self.f.parse(i)?;
            self.g.parse(i)
        }
    }
    pub struct Terminated<F, G> {
        f: F,
        g: G,
    }
    impl<I, E: ParseError<I>, F: Parser<I, Error = E>, G: Parser<I, Error = E>> Parser<I> for Terminated<F, G> {
        type Output = <F as Parser<I>>::Output;
        type Error = E;
        fn parse(&mut self, i: I) -> IResult<I, Self::Output, E> {
            let (i, o) = self.f.parse(i)?;
            let (i, _) = self.g.parse(i)?;
            Ok((i, o))
        }
    }
    pub fn preceded<I, O, E: ParseError<I>, F, G>(first: F, second: G) -> impl Parser<I, Output = O, Error = E>
    where
        F: Parser<I, Error = E>,
        G: Parser<I, Output = O, Error = E>,
    {
        Preceded { f: first, g: second }
    }
    pub fn terminated<I, O, E: ParseError<I>, F, G>(first: F, second: G) -> impl Parser<I, Output = O, Error = E>
    where
        F: Parser<I, Output = O, Error = E>,
        G: Parser<I, Error = E>,
    {
        Terminated { f: first, g: second }
    }
    pub fn delimited<I, O, E: ParseError<I>, F, G, H>(
        first: F,
        second: G,
        third: H,
    ) -> impl Parser<I, Output = O, Error = E>
    where
        F: Parser<I, Error = E>,
        G: Parser<I, Output = O, Error = E>,
        H: Parser<I, Error = E>,
    {
        preceded(first, terminated(second, third))
    }
    pub fn tag<T, I, E: ParseError<I>>(t: T) -> impl Fn(I) -> IResult<I, I, E>
    where
        I: Input + Compare<T>,
        T: Input,
    {
        move |i: I| {
            let n = t.len();
            if i.starts(t.clone()) {
                Ok(i.split(n))
            } else {
                Err(NErr::Error(E::from_kind(i, 1)))
            }
        }
    }
    pub fn space0<T, E: ParseError<T>>(input: T) -> IResult<T, T, E>
    where
        T: Input,
        <T as Input>::Item: AsChar,
    {
        let mut n = 0;
        while input.at(n).is_some_and(|c| c.ch() == ' ') {
            n += 1;
        }
        Ok(input.split(n))
    }
    pub fn line_ending<T, E: ParseError<T>>(input: T) -> IResult<T, T, E>
    where
        T: Input + Compare<&'static str>,
    {
        if input.starts("\n") {
            Ok(input.split(1))
        } else {
            Err(NErr::Error(E::from_kind(input, 2)))
        }
    }
    pub fn digit1<T, E: ParseError<T>>(input: T) -> IResult<T, T, E>
    where
        T: Input,
        <T as Input>::Item: AsChar,
    {
        let mut n = 0;
        while input.at(n).is_some_and(|c| c.ch().is_ascii_digit()) {
            n += 1;
        }
        if n == 0 {
            Err(NErr::Error(E::from_kind(input, 3)))
        } else {
            Ok(input.split(n))
        }
    }
    pub fn chr<I, Error: ParseError<I>>(c: char) -> impl Parser<I, Output = char, Error = Error>
    where
        I: Input,
        <I as Input>::Item: AsChar,
    {
        Chr {
            c,
            e: std::marker::PhantomData,
        }
    }
    pub struct Chr<E> {
        c: char,
        e: std::marker::PhantomData<E>,
    }
    impl<I, Error: ParseError<I>> Parser<I> for Chr<Error>
    where
        I: Input,
        <I as Input>::Item: AsChar,
    {
        type Output = char;
        type Error = Error;
        fn parse(&mut self, i: I) -> IResult<I, char, Error> {
            match i.at(0).map(|x| x.ch() == self.c) {
                Some(true) => Ok((i.split(1).0, self.c)),
                _ => Err(NErr::Error(Error::from_kind(i, 4))),
            }
        }
    }
    pub struct Opt<F> {
        parser: F,
    }
    pub fn opt<I: Clone, E: ParseError<I>, F>(
        f: F,
    ) -> impl Parser<I, Output = Option<<F as Parser<I>>::Output>, Error = E>
    where
        F: Parser<I, Error = E>,
    {
        Opt { parser: f }
    }
    impl<I, F: Parser<I>> Parser<I> for Opt<F>
    where
        I: Clone,
    {
        type Output = Option<<F as Parser<I>>::Output>;
        type Error = <F as Parser<I>>::Error;
        fn parse(&mut self, input: I) -> IResult<I, Self::Output, Self::Error> {
            let i = input.clone();
            match self.parser.parse(input) {
                Ok((i, o)) => Ok((i, Some(o))),
                Err(NErr::Error(_)) => Ok((i, None)),
                Err(e) => Err(e),
            }
        }
    }
    pub struct Recognize<F> {
        parser: F,
    }
    pub fn recognize<I: Clone + Input, E: ParseError<I>, F>(parser: F) -> impl Parser<I, Output = I, Error = E>
    where
        F: Parser<I, Error = E>,
    {
        Recognize { parser }
    }
    impl<I, F> Parser<I> for Recognize<F>
    where
        I: Clone + Input,
        F: Parser<I>,
    {
        type Output = I;
        type Error = <F as Parser<I>>::Error;
        fn parse(&mut self, input: I) -> IResult<I, I, Self::Error> {
            let i = input.clone();
            let (r, _) = self.parser.parse(input)?;
            Ok(Input::split(&i, Input::len(&i) - Input::len(&r)))
        }
    }
    fn integer(input: &str) -> IResult<&str, &str> {
        recognize(preceded(opt(chr('-')), digit1)).parse(input)
    }
    pub fn main() {
        println!("{:?} {:?} {:?}", integer("-12x"), integer("3"), integer("x"));
    }
}

// map_res: the inner parser emits its output in the outer one's error mode
mod emit_beside_check {
    use std::marker::PhantomData;
    #[derive(Debug)]
    pub enum Err<F, E = F> {
        Inc(u8),
        Error(E),
        Failure(F),
    }
    type IResult<I, O, E> = Result<(I, O), self::Err<E>>;
    type PResult<OM, I, O, E> = Result<
        (I, <<OM as OutputMode>::Output as Mode>::Output<O>),
        self::Err<E, <<OM as OutputMode>::Error as Mode>::Output<E>>,
    >;
    pub trait Mode {
        type Output<T>;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T>;
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U>;
    }
    pub struct Emit;
    impl Mode for Emit {
        type Output<T> = T;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T> {
            f()
        }
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U> {
            f(x)
        }
    }
    pub struct Check;
    impl Mode for Check {
        type Output<T> = ();
        fn bind<T, F: FnOnce() -> T>(_: F) -> Self::Output<T> {}
        fn map<T, U, F: FnOnce(T) -> U>(_: Self::Output<T>, _: F) -> Self::Output<U> {}
    }
    pub trait OutputMode {
        type Output: Mode;
        type Error: Mode;
    }
    pub struct OutputM<M, EM> {
        m: PhantomData<(M, EM)>,
    }
    impl<M: Mode, EM: Mode> OutputMode for OutputM<M, EM> {
        type Output = M;
        type Error = EM;
    }
    pub trait ParseError<I>: Sized {
        fn new(i: I) -> Self;
    }
    #[derive(Debug)]
    pub struct Error<I>(I);
    impl<I> ParseError<I> for Error<I> {
        fn new(i: I) -> Self {
            Error(i)
        }
    }
    pub trait Parser<I> {
        type Output;
        type Error: ParseError<I>;
        fn process<OM: OutputMode>(&mut self, i: I) -> PResult<OM, I, Self::Output, Self::Error>;
        fn parse(&mut self, i: I) -> IResult<I, Self::Output, Self::Error> {
            self.process::<OutputM<Emit, Emit>>(i)
        }
    }
    impl<I, O, E: ParseError<I>, F> Parser<I> for F
    where
        F: FnMut(I) -> IResult<I, O, E>,
    {
        type Output = O;
        type Error = E;
        fn process<OM: OutputMode>(&mut self, i: I) -> PResult<OM, I, Self::Output, Self::Error> {
            let (i, o) = self(i).map_err(|e| match e {
                self::Err::Inc(n) => self::Err::Inc(n),
                self::Err::Error(e) => self::Err::Error(OM::Error::bind(|| e)),
                self::Err::Failure(e) => self::Err::Failure(e),
            })?;
            Ok((i, OM::Output::bind(|| o)))
        }
    }
    fn first(i: &str) -> IResult<&str, char, Error<&str>> {
        match i.chars().next() {
            Some(c) => Ok((&i[c.len_utf8()..], c)),
            None => Result::Err(self::Err::Error(Error(i))),
        }
    }
    pub struct MapRes<F, G> {
        f: F,
        g: G,
    }
    impl<I, O2, E2, F, G> Parser<I> for MapRes<F, G>
    where
        I: Clone,
        F: Parser<I>,
        G: FnMut(<F as Parser<I>>::Output) -> Result<O2, E2>,
    {
        type Output = O2;
        type Error = <F as Parser<I>>::Error;
        fn process<OM: OutputMode>(&mut self, i: I) -> PResult<OM, I, Self::Output, Self::Error> {
            let (input, o1) = self.f.process::<OutputM<Emit, OM::Error>>(i.clone())?;
            match (self.g)(o1) {
                Ok(o2) => Ok((input, OM::Output::bind(|| o2))),
                Result::Err(_) => Result::Err(self::Err::Error(OM::Error::bind(|| <F as Parser<I>>::Error::new(i)))),
            }
        }
    }
    pub fn main() {
        let mut p = MapRes {
            f: first,
            g: |c: char| c.to_digit(10).ok_or(()),
        };
        println!("{:?} {:?}", p.parse("1a"), p.parse("a"));
        println!("{:?}", p.process::<OutputM<Check, Check>>("x").is_ok());
        println!("{:?}", p.process::<OutputM<Check, Emit>>("7").is_ok());
    }
}

// opt: the inner parser's error mode is Check
mod optional_in_check_mode {
    use std::marker::PhantomData;
    #[derive(Debug)]
    pub enum Err<F, E = F> {
        Inc(u8),
        Error(E),
        Failure(F),
    }
    type IResult<I, O, E> = Result<(I, O), self::Err<E>>;
    type PResult<OM, I, O, E> = Result<
        (I, <<OM as OutputMode>::Output as Mode>::Output<O>),
        self::Err<E, <<OM as OutputMode>::Error as Mode>::Output<E>>,
    >;
    pub trait Mode {
        type Output<T>;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T>;
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U>;
    }
    pub struct Emit;
    impl Mode for Emit {
        type Output<T> = T;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T> {
            f()
        }
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U> {
            f(x)
        }
    }
    pub struct Check;
    impl Mode for Check {
        type Output<T> = ();
        fn bind<T, F: FnOnce() -> T>(_: F) -> Self::Output<T> {}
        fn map<T, U, F: FnOnce(T) -> U>(_: Self::Output<T>, _: F) -> Self::Output<U> {}
    }
    pub trait OutputMode {
        type Output: Mode;
        type Error: Mode;
    }
    pub struct OutputM<M, EM> {
        m: PhantomData<(M, EM)>,
    }
    impl<M: Mode, EM: Mode> OutputMode for OutputM<M, EM> {
        type Output = M;
        type Error = EM;
    }
    pub trait ParseError<I>: Sized {
        fn new(i: I) -> Self;
    }
    #[derive(Debug)]
    pub struct Error<I>(I);
    impl<I> ParseError<I> for Error<I> {
        fn new(i: I) -> Self {
            Error(i)
        }
    }
    pub trait Parser<I> {
        type Output;
        type Error: ParseError<I>;
        fn process<OM: OutputMode>(&mut self, i: I) -> PResult<OM, I, Self::Output, Self::Error>;
        fn parse(&mut self, i: I) -> IResult<I, Self::Output, Self::Error> {
            self.process::<OutputM<Emit, Emit>>(i)
        }
    }
    impl<I, O, E: ParseError<I>, F> Parser<I> for F
    where
        F: FnMut(I) -> IResult<I, O, E>,
    {
        type Output = O;
        type Error = E;
        fn process<OM: OutputMode>(&mut self, i: I) -> PResult<OM, I, Self::Output, Self::Error> {
            let (i, o) = self(i).map_err(|e| match e {
                self::Err::Inc(n) => self::Err::Inc(n),
                self::Err::Error(e) => self::Err::Error(OM::Error::bind(|| e)),
                self::Err::Failure(e) => self::Err::Failure(e),
            })?;
            Ok((i, OM::Output::bind(|| o)))
        }
    }
    fn first(i: &str) -> IResult<&str, char, Error<&str>> {
        match i.chars().next() {
            Some(c) => Ok((&i[c.len_utf8()..], c)),
            None => Result::Err(self::Err::Error(Error(i))),
        }
    }
    pub struct Opt<F> {
        parser: F,
    }
    impl<I, F: Parser<I>> Parser<I> for Opt<F>
    where
        I: Clone,
    {
        type Output = Option<<F as Parser<I>>::Output>;
        type Error = <F as Parser<I>>::Error;
        fn process<OM: OutputMode>(&mut self, input: I) -> PResult<OM, I, Self::Output, Self::Error> {
            let i = input.clone();
            match self.parser.process::<OutputM<OM::Output, Check>>(input) {
                Ok((i, o)) => Ok((i, OM::Output::map(o, Some))),
                Result::Err(self::Err::Error(_)) => panic!(),
                Result::Err(self::Err::Failure(e)) => Result::Err(self::Err::Failure(e)),
                Result::Err(self::Err::Inc(i)) => Result::Err(self::Err::Inc(i)),
            }
        }
    }
    pub fn main() {
        println!("{:?}", Opt { parser: first }.parse("1a"));
    }
}

// map_res with an error of the closure's own type (av1-grain)
mod external_error_in_a_closure {
    use std::marker::PhantomData;
    #[derive(Debug)]
    pub enum Err<F, E = F> {
        Inc(u8),
        Error(E),
        Failure(F),
    }
    type IResult<I, O, E> = Result<(I, O), self::Err<E>>;
    type PResult<OM, I, O, E> = Result<
        (I, <<OM as OutputMode>::Output as Mode>::Output<O>),
        self::Err<E, <<OM as OutputMode>::Error as Mode>::Output<E>>,
    >;
    pub trait Mode {
        type Output<T>;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T>;
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U>;
    }
    pub struct Emit;
    impl Mode for Emit {
        type Output<T> = T;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T> {
            f()
        }
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U> {
            f(x)
        }
    }
    pub struct Check;
    impl Mode for Check {
        type Output<T> = ();
        fn bind<T, F: FnOnce() -> T>(_: F) -> Self::Output<T> {}
        fn map<T, U, F: FnOnce(T) -> U>(_: Self::Output<T>, _: F) -> Self::Output<U> {}
    }
    pub trait OutputMode {
        type Output: Mode;
        type Error: Mode;
    }
    pub struct OutputM<M, EM> {
        m: PhantomData<(M, EM)>,
    }
    impl<M: Mode, EM: Mode> OutputMode for OutputM<M, EM> {
        type Output = M;
        type Error = EM;
    }
    pub trait ParseError<I>: Sized {
        fn new(i: I) -> Self;
    }
    #[derive(Debug)]
    pub struct Error<I>(I);
    impl<I> ParseError<I> for Error<I> {
        fn new(i: I) -> Self {
            Error(i)
        }
    }
    pub trait Parser<I> {
        type Output;
        type Error: ParseError<I>;
        fn process<OM: OutputMode>(&mut self, i: I) -> PResult<OM, I, Self::Output, Self::Error>;
        fn parse(&mut self, i: I) -> IResult<I, Self::Output, Self::Error> {
            self.process::<OutputM<Emit, Emit>>(i)
        }
    }
    impl<I, O, E: ParseError<I>, F> Parser<I> for F
    where
        F: FnMut(I) -> IResult<I, O, E>,
    {
        type Output = O;
        type Error = E;
        fn process<OM: OutputMode>(&mut self, i: I) -> PResult<OM, I, Self::Output, Self::Error> {
            let (i, o) = self(i).map_err(|e| match e {
                self::Err::Inc(n) => self::Err::Inc(n),
                self::Err::Error(e) => self::Err::Error(OM::Error::bind(|| e)),
                self::Err::Failure(e) => self::Err::Failure(e),
            })?;
            Ok((i, OM::Output::bind(|| o)))
        }
    }
    fn first(i: &str) -> IResult<&str, char, Error<&str>> {
        match i.chars().next() {
            Some(c) => Ok((&i[c.len_utf8()..], c)),
            None => Result::Err(self::Err::Error(Error(i))),
        }
    }
    pub trait FromExt<I, E> {
        fn from_external_error(i: I, k: u8, e: E) -> Self;
    }
    impl<I, E> FromExt<I, E> for Error<I> {
        fn from_external_error(i: I, _: u8, _: E) -> Self {
            Error(i)
        }
    }
    pub struct MapRes<F, G> {
        f: F,
        g: G,
    }
    impl<I, O2, E2, F, G> Parser<I> for MapRes<F, G>
    where
        I: Clone,
        <F as Parser<I>>::Error: FromExt<I, E2>,
        F: Parser<I>,
        G: FnMut(<F as Parser<I>>::Output) -> Result<O2, E2>,
    {
        type Output = O2;
        type Error = <F as Parser<I>>::Error;
        fn process<OM: OutputMode>(&mut self, i: I) -> PResult<OM, I, Self::Output, Self::Error> {
            let (input, o1) = self.f.process::<OutputM<Emit, OM::Error>>(i.clone())?;
            match (self.g)(o1) {
                Ok(o2) => Ok((input, OM::Output::bind(|| o2))),
                Result::Err(e) => Result::Err(self::Err::Error(OM::Error::bind(|| {
                    <F as Parser<I>>::Error::from_external_error(i, 1, e)
                }))),
            }
        }
    }
    #[derive(Debug)]
    pub enum NomErr<E> {
        Failure(E),
    }
    fn sy(input: &str) -> IResult<&str, u8, Error<&str>> {
        let (input, v) = MapRes {
            f: first,
            g: |c: char| {
                let mut n = 0;
                for x in [c] {
                    n += x
                        .to_digit(10)
                        .map(|d| d as u8)
                        .ok_or_else(|| NomErr::<Error<&str>>::Failure(Error::from_external_error(input, 1, "no")))?;
                }
                Ok::<_, NomErr<Error<&str>>>(n)
            },
        }
        .parse(input)?;
        Ok((input, v))
    }
    pub fn main() {
        println!("{:?} {:?}", sy("1a"), sy("a"));
    }
}

// map_res over preceded
mod preceded_and_mapped {
    use std::marker::PhantomData;
    #[derive(Debug)]
    pub enum Err<F, E = F> {
        Inc(u8),
        Error(E),
        Failure(F),
    }
    type IResult<I, O, E> = Result<(I, O), self::Err<E>>;
    type PResult<OM, I, O, E> = Result<
        (I, <<OM as OutputMode>::Output as Mode>::Output<O>),
        self::Err<E, <<OM as OutputMode>::Error as Mode>::Output<E>>,
    >;
    pub trait Mode {
        type Output<T>;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T>;
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U>;
    }
    pub struct Emit;
    impl Mode for Emit {
        type Output<T> = T;
        fn bind<T, F: FnOnce() -> T>(f: F) -> Self::Output<T> {
            f()
        }
        fn map<T, U, F: FnOnce(T) -> U>(x: Self::Output<T>, f: F) -> Self::Output<U> {
            f(x)
        }
    }
    pub struct Check;
    impl Mode for Check {
        type Output<T> = ();
        fn bind<T, F: FnOnce() -> T>(_: F) -> Self::Output<T> {}
        fn map<T, U, F: FnOnce(T) -> U>(_: Self::Output<T>, _: F) -> Self::Output<U> {}
    }
    pub trait OutputMode {
        type Output: Mode;
        type Error: Mode;
    }
    pub struct OutputM<M, EM> {
        m: PhantomData<(M, EM)>,
    }
    impl<M: Mode, EM: Mode> OutputMode for OutputM<M, EM> {
        type Output = M;
        type Error = EM;
    }
    pub trait ParseError<I>: Sized {
        fn new(i: I) -> Self;
    }
    #[derive(Debug)]
    pub struct Error<I>(I);
    impl<I> ParseError<I> for Error<I> {
        fn new(i: I) -> Self {
            Error(i)
        }
    }
    pub trait Parser<I> {
        type Output;
        type Error: ParseError<I>;
        fn process<OM: OutputMode>(&mut self, i: I) -> PResult<OM, I, Self::Output, Self::Error>;
        fn parse(&mut self, i: I) -> IResult<I, Self::Output, Self::Error> {
            self.process::<OutputM<Emit, Emit>>(i)
        }
    }
    impl<I, O, E: ParseError<I>, F> Parser<I> for F
    where
        F: FnMut(I) -> IResult<I, O, E>,
    {
        type Output = O;
        type Error = E;
        fn process<OM: OutputMode>(&mut self, i: I) -> PResult<OM, I, Self::Output, Self::Error> {
            let (i, o) = self(i).map_err(|e| match e {
                self::Err::Inc(n) => self::Err::Inc(n),
                self::Err::Error(e) => self::Err::Error(OM::Error::bind(|| e)),
                self::Err::Failure(e) => self::Err::Failure(e),
            })?;
            Ok((i, OM::Output::bind(|| o)))
        }
    }
    fn first(i: &str) -> IResult<&str, char, Error<&str>> {
        match i.chars().next() {
            Some(c) => Ok((&i[c.len_utf8()..], c)),
            None => Result::Err(self::Err::Error(Error(i))),
        }
    }
    pub trait FromExt<I, E> {
        fn from_external_error(i: I, k: u8, e: E) -> Self;
    }
    impl<I, E> FromExt<I, E> for Error<I> {
        fn from_external_error(i: I, _: u8, _: E) -> Self {
            Error(i)
        }
    }
    pub struct MapRes<F, G> {
        f: F,
        g: G,
    }
    impl<I, O2, E2, F, G> Parser<I> for MapRes<F, G>
    where
        I: Clone,
        <F as Parser<I>>::Error: FromExt<I, E2>,
        F: Parser<I>,
        G: FnMut(<F as Parser<I>>::Output) -> Result<O2, E2>,
    {
        type Output = O2;
        type Error = <F as Parser<I>>::Error;
        fn process<OM: OutputMode>(&mut self, i: I) -> PResult<OM, I, Self::Output, Self::Error> {
            let (input, o1) = self.f.process::<OutputM<Emit, OM::Error>>(i.clone())?;
            match (self.g)(o1) {
                Ok(o2) => Ok((input, OM::Output::bind(|| o2))),
                Result::Err(e) => Result::Err(self::Err::Error(OM::Error::bind(|| {
                    <F as Parser<I>>::Error::from_external_error(i, 1, e)
                }))),
            }
        }
    }
    pub struct Preceded<F, G> {
        f: F,
        g: G,
    }
    impl<I, E: ParseError<I>, F: Parser<I, Error = E>, G: Parser<I, Error = E>> Parser<I> for Preceded<F, G> {
        type Output = <G as Parser<I>>::Output;
        type Error = E;
        fn process<OM: OutputMode>(&mut self, i: I) -> PResult<OM, I, Self::Output, Self::Error> {
            let (i, _) = self.f.process::<OutputM<Check, OM::Error>>(i)?;
            let (i, o2) = self.g.process::<OM>(i)?;
            Ok((i, o2))
        }
    }
    pub fn main() {
        let mut p = MapRes {
            f: Preceded { f: first, g: first },
            g: |c: char| c.to_digit(10).ok_or(()),
        };
        println!("{:?} {:?}", p.parse("a1"), p.parse("1a"));
        println!("{:?}", p.process::<OutputM<Emit, Emit>>("a1").is_ok());
    }
}

fn main() {
    mode_of_a_combinator::main();
    recognize_of_optional::main();
    emit_beside_check::main();
    optional_in_check_mode::main();
    external_error_in_a_closure::main();
    preceded_and_mapped::main();
}
