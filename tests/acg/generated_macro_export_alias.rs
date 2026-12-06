macro_rules! make_subtag {
    ($export:ident, $alias:ident) => {
        #[macro_export]
        macro_rules! $export {
            ($word:literal) => { $word };
        }
        pub use $export as $alias;
    };
}

mod names {
    make_subtag!(export_language, language);
    pub const LANG: &str = language!("ja");
}

use names::language as make_language;

fn main() {
    println!("{} {}", names::LANG, make_language!("en"));
}
