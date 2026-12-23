// combine's `tuple_choice_parser!`: a `parse_mode_choice!(Input);` call is an item of an impl whose head (twenty
// type parameters, each bound in the where clause) runs to some 300 tokens; the call's `;` goes with it, as
// with a short head. And a constant counted by the `len()` of an array of `stringify!`s, of an impl's type
// parameters too (`[$(stringify!($id)),+].len()`), whose names in them are text, not a use of them
pub trait Parser<Input> {
    type Output;
    fn parse(&mut self, input: &mut Input) -> Option<Self::Output>;
}

pub trait Choice<Input> {
    type Output;
    fn first(&mut self, input: &mut Input) -> Option<Self::Output>;
    fn count(&self) -> usize;
}

macro_rules! choice_methods {
    (Input) => {
        fn first(&mut self, input: &mut Input) -> Option<Self::Output> {
            self.pick(input)
        }
        fn count(&self) -> usize {
            Self::WIDTH
        }
    };
}

macro_rules! tuple_choice {
    ($head: ident) => {
        tuple_choice_inner!($head);
    };
    ($head: ident $($id: ident)+) => {
        tuple_choice_inner!($head $($id)+);
        tuple_choice!($($id)+);
    };
}

macro_rules! tuple_choice_inner {
    ($($id: ident)+) => {
        #[allow(non_snake_case)]
        impl<Input, Output $(,$id)+> Choice<Input> for ($($id,)+)
        where
            Input: Clone,
            $($id: Parser<Input, Output = Output>),+
        {
            type Output = Output;
            choice_methods!(Input);
        }

        #[allow(non_snake_case)]
        impl<Input, Output $(,$id)+> Pick<Input, Output> for ($($id,)+)
        where
            Input: Clone,
            $($id: Parser<Input, Output = Output>),+
        {
            const WIDTH: usize = [$(stringify!($id)),+].len();
            fn pick(&mut self, input: &mut Input) -> Option<Output> {
                let ($(ref mut $id,)+) = *self;
                $(
                    let mut at = input.clone();
                    if let Some(x) = $id.parse(&mut at) {
                        *input = at;
                        return Some(x);
                    }
                )+
                None
            }
        }
    };
}

pub trait Pick<Input, Output> {
    const WIDTH: usize;
    fn pick(&mut self, input: &mut Input) -> Option<Output>;
}

#[derive(Clone, Copy)]
pub struct Digit(u32);

impl<'a> Parser<&'a str> for Digit {
    type Output = u32;
    fn parse(&mut self, input: &mut &'a str) -> Option<u32> {
        let c = input.chars().next()?.to_digit(10)?;
        if c != self.0 {
            return None;
        }
        *input = &input[1..];
        Some(c * 10)
    }
}

tuple_choice!(A B C D E F G H I J K L M N O P Q R S T);

pub struct Named<T>(T);

impl<T> Named<T> {
    const NAME_LEN: usize = concat!("Named(", stringify!(T), ")").len();
}

const PAIR: usize = [stringify!(a), stringify!(b)].len();

fn main() {
    let d = |n| Digit(n);
    let mut wide = (d(0), d(1), d(2), d(3), d(4), d(5), d(6), d(7), d(8), d(9), d(0), d(1), d(2), d(3), d(4), d(5), d(6), d(7), d(8), d(9));
    let mut input = "93";
    println!("{:?} {:?} {:?} {}", wide.first(&mut input), wide.first(&mut input), wide.first(&mut input), wide.count());
    let mut one = (d(5),);
    let mut five = "5x";
    println!("{:?} {:?} {} {:?}", one.first(&mut five), one.first(&mut five), one.count(), five);
    println!("{} {} {}", Named::<u8>::NAME_LEN, PAIR, Named(1u8).0);
}
