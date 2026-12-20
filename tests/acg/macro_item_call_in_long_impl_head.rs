// A macro call that expands to impl items, `mode_fns!(Input);`, in an impl whose head is long: combine's
// `tuple_choice_parser!(A B .. Z)`, an impl for a tuple of 24 parsers with a bound on each in its where clause, has
// `parse_mode_choice!(Input);` among its items. The call is an item, its `;` the call's own.
trait Choice<Input> {
    fn first(&self, i: Input) -> usize;
    fn partial(&self, i: Input) -> usize;
    fn mode(&self, m: usize, i: Input) -> usize;
}
trait Parser<Input> {
    type Output;
    fn parse(&self, i: Input) -> Option<Self::Output>;
}
struct Lit(u8);
impl Parser<u8> for Lit {
    type Output = u8;
    fn parse(&self, i: u8) -> Option<u8> {
        (i == self.0).then_some(i)
    }
}
macro_rules! mode_fns {
    (Input) => {
        fn first(&self, i: Input) -> usize {
            self.mode(1, i)
        }
        fn partial(&self, i: Input) -> usize {
            self.mode(2, i)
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
        impl<Input: Copy, Output, $($id),+> Choice<Input> for ($($id,)+)
        where
            $($id: Parser<Input, Output = Output>),+
        {
            mode_fns!(Input);
            fn mode(&self, m: usize, i: Input) -> usize {
                let ($(ref $id,)+) = *self;
                let mut k = 0;
                $(
                    k += 1;
                    if $id.parse(i).is_some() {
                        return m * 100 + k;
                    }
                )+
                m * 100
            }
        }
    };
}
tuple_choice!(A B C D E F G H I J K L M N O P Q R S T U V X Y Z);

fn main() {
    let small = (Lit(1), Lit(2), Lit(3));
    println!("{} {} {}", small.first(2), small.partial(3), small.first(9));
    let big = (
        Lit(1), Lit(2), Lit(3), Lit(4), Lit(5), Lit(6), Lit(7), Lit(8), Lit(9), Lit(10), Lit(11), Lit(12),
        Lit(13), Lit(14), Lit(15), Lit(16), Lit(17), Lit(18), Lit(19), Lit(20), Lit(21), Lit(22), Lit(23), Lit(24),
    );
    println!("{} {} {}", big.first(24), big.partial(13), big.partial(0));
}
