mod anstyle {
    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    pub enum AnsiColor { Black, Red, Green }
    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    pub struct RgbColor(pub u8, pub u8, pub u8);
    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    pub enum Color { Ansi(AnsiColor), Ansi256(u8), Rgb(RgbColor) }
    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    pub struct Effects(u16);
    impl Effects {
        const PLAIN: Self = Effects(0);
        pub const BOLD: Self = Self(1 << 0);
        pub const UNDERLINE: Self = Self(1 << 3);
        pub const fn new() -> Self { Self::PLAIN }
        pub const fn insert(mut self, other: Self) -> Self { self.0 |= other.0; self }
    }
    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    pub struct Style { fg: Option<Color>, bg: Option<Color>, underline: Option<Color>, effects: Effects }
    impl Style {
        pub const fn new() -> Self { Self { fg: None, bg: None, underline: None, effects: crate::anstyle::Effects::new() } }
        pub const fn fg_color(mut self, fg: Option<Color>) -> Self { self.fg = fg; self }
        pub const fn bold(mut self) -> Self { self.effects = self.effects.insert(crate::anstyle::Effects::BOLD); self }
        pub const fn underline(mut self) -> Self { self.effects = self.effects.insert(crate::anstyle::Effects::UNDERLINE); self }
    }
}
use anstyle::*;
#[derive(Clone, Debug)]
pub struct Styles { header: Style, error: Style, context: Style, context_value: Option<Style> }
impl Styles {
    pub const fn styled() -> Self {
        Self {
            header: Style::new().bold().underline(),
            error: Style::new().fg_color(Some(Color::Ansi(AnsiColor::Red))).bold(),
            context: Style::new(),
            context_value: None,
        }
    }
    pub const fn get_context_value(&self) -> &Style { match &self.context_value { Some(s) => s, None => &self.context } }
}
impl Default for &'_ Styles {
    fn default() -> Self { const STYLES: Styles = Styles::styled(); &STYLES }
}
fn main() {
    let s: &Styles = Default::default();
    println!("{:?}", s);
    println!("{:?}", s.get_context_value());
}
