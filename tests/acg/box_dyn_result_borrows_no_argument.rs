// A call whose result is a `Box<dyn Trait>` with no lifetime written ('static, the default object lifetime of a
// box) borrows none of its arguments: png's `self.transform_fn = Some(create_transform_fn(self.info(), ..)?)`
// followed by writes to other fields of self. Also through a type alias, and where the argument's type has a
// lifetime of its own (`&Info` of `Info<'a>`), as rustc accepts.
use std::fmt::Display;

pub struct Info<'a> { pub width: u32, pub name: &'a str }
pub struct Plain { pub width: u32 }

type Transform = Box<dyn Fn(&[u8], &Info) -> usize + Send + Sync>;
type Step = Box<dyn Fn(u8) -> u8>;

fn transform(info: &Info) -> Result<Transform, String> {
    let w = info.width as usize;
    Ok(Box::new(move |row, i| row.len() + w + i.width as usize))
}
fn step(plain: &Plain) -> Box<dyn Fn(u8) -> u8> {
    let w = plain.width as u8;
    Box::new(move |x| x + w)
}
fn maybe(plain: &Plain) -> Option<Step> {
    let w = plain.width as u8;
    Some(Box::new(move |x| x * w))
}
fn label(info: &Info) -> Box<dyn Display> {
    Box::new(format!("{}:{}", info.name, info.width))
}

struct Decoder {
    info: Info<'static>,
    plain: Plain,
    transform: Option<Transform>,
    step: Option<Box<dyn Fn(u8) -> u8>>,
    scale: Option<Step>,
    label: Option<Box<dyn Display>>,
    frames: u32,
}

impl Decoder {
    fn info(&self) -> &Info<'static> { &self.info }
    fn plain(&self) -> &Plain { &self.plain }
    fn start(&mut self) -> Result<(), String> {
        self.transform = Some(transform(self.info())?);
        self.frames += 1;
        self.step = Some(step(self.plain()));
        self.frames += 1;
        self.scale = maybe(self.plain());
        self.frames += 1;
        self.label = Some(label(self.info()));
        self.frames += 1;
        Ok(())
    }
}

fn main() {
    let mut d = Decoder {
        info: Info { width: 3, name: "rgb" },
        plain: Plain { width: 2 },
        transform: None,
        step: None,
        scale: None,
        label: None,
        frames: 0,
    };
    d.start().unwrap();
    let t = d.transform.as_ref().unwrap();
    println!("{}", t(&[1, 2, 3, 4], &d.info));
    println!("{} {}", (d.step.as_ref().unwrap())(5), (d.scale.as_ref().unwrap())(5));
    println!("{} {}", d.label.as_ref().unwrap(), d.frames);
}
