#![allow(dead_code)]
use std::sync::Arc;
struct Source<R> { data: R, more: Option<Arc<Source<R>>> }
struct Units<R> { field: R }
impl<R: Copy> Units<R> {
    fn parse(src: &Source<R>) -> Result<Self, ()> {
        Ok(Units { field: src.data })
    }
}
struct Context<R> {
    sections: Arc<Source<R>>,
    units: Units<R>,
    more: Units<R>,
}
impl<R: Copy> Context<R> {
    fn from_arc(sections: Arc<Source<R>>) -> Result<Context<R>, ()> {
        let units = Units::parse(&sections)?;
        let more = if let Some(sup) = sections.more.as_ref() {
            Units::parse(sup)?
        } else {
            Units::parse(&sections)?
        };
        Ok(Context { sections, units, more })
    }
}
fn main() {
    let s = String::from("hi");
    let data = s.as_str();
    let child = Source { data: "child", more: None };
    for more in [None, Some(Arc::new(child))] {
        let ctx = Context::from_arc(Arc::new(Source { data, more })).unwrap();
        println!("{} {} {}", ctx.sections.data, ctx.units.field, ctx.more.field);
    }
}
