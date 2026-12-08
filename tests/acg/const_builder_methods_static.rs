#[derive(Copy, Clone, Debug)]
enum AnsiColor { Black, Red, Green }
#[derive(Copy, Clone, Debug)]
struct Ansi256Color(u8);
#[derive(Copy, Clone, Debug)]
struct RgbColor(u8, u8, u8);
#[derive(Copy, Clone, Debug)]
enum Color { Ansi(AnsiColor), Ansi256(Ansi256Color), Rgb(RgbColor) }
#[derive(Copy, Clone, Debug)]
struct Effects(u16);
#[derive(Copy, Clone, Debug)]
struct Style { fg: Option<Color>, bg: Option<Color>, ul: Option<Color>, effects: Effects }
impl Style {
    const fn new() -> Self { Style { fg: None, bg: None, ul: None, effects: Effects(0) } }
    const fn fg(mut self, c: Color) -> Self { self.fg = Some(c); self }
    const fn bold(mut self) -> Self { self.effects = Effects(self.effects.0 | 1); self }
}
#[derive(Clone, Debug)]
struct Styles { header: Style, context: Style, context_value: Option<Style> }
impl Styles {
    const fn styled() -> Self { Styles { header: Style::new().bold().fg(Color::Ansi(AnsiColor::Green)), context: Style::new(), context_value: None } }
    const fn plain() -> Self { Styles { header: Style::new(), context: Style::new(), context_value: Some(Style::new().fg(Color::Rgb(RgbColor(1,2,3)))) } }
    fn get_context_value(&self) -> &Style { match &self.context_value { Some(s) => s, None => &self.context } }
}
static SA: Styles = Styles::styled();
static SB: Styles = Styles::plain();
static ST: Style = Style::new().bold().fg(Color::Ansi(AnsiColor::Red));
fn a() -> &'static Styles { const S: Styles = Styles::styled(); &S }
fn main() {
    println!("{:?}", ST);
    println!("{:?}", SA); println!("{:?}", SB);
    println!("{:?}", a().get_context_value());
    println!("{:?}", SB.get_context_value());
}
