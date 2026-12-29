// A trait object that leaves a type parameter of its trait to its default is the one that writes the default:
// `dyn Connector<Out = T>` of `trait Connector<In = ()>` is `dyn Connector<(), Out = T>` (ureq's agent.rs)
use std::fmt::Debug;

pub trait Transport: Debug {
    fn name(&self) -> String;
}
impl Transport for () {
    fn name(&self) -> String {
        "unit".to_string()
    }
}
#[derive(Debug)]
struct Tcp(u16);
impl Transport for Tcp {
    fn name(&self) -> String {
        format!("tcp:{}", self.0)
    }
}
impl Transport for Box<dyn Transport> {
    fn name(&self) -> String {
        format!("boxed {}", (**self).name())
    }
}

pub trait Connector<In: Transport = ()>: Debug {
    type Out: Transport;
    fn connect(&self, chained: Option<In>) -> Option<Self::Out>;
}

#[derive(Debug)]
struct Direct(u16);
impl Connector<()> for Direct {
    type Out = Box<dyn Transport>;
    fn connect(&self, chained: Option<()>) -> Option<Self::Out> {
        match chained {
            Some(()) => None,
            None => Some(Box::new(Tcp(self.0))),
        }
    }
}

pub trait Scale<By = u8> {
    fn scale(&self, by: By) -> u32;
}
struct Meter(u32);
impl Scale for Meter {
    fn scale(&self, by: u8) -> u32 {
        self.0 * by as u32
    }
}

struct Pool {
    connector: Box<dyn Connector<Out = Box<dyn Transport>>>,
}
impl Pool {
    fn new(connector: Box<dyn Connector<Out = Box<dyn Transport>>>) -> Self {
        Pool { connector }
    }
}

fn with_parts(connector: Box<dyn Connector<(), Out = Box<dyn Transport>>>) -> Pool {
    Pool::new(connector)
}

fn scaled(s: &dyn Scale<u8>) -> &dyn Scale {
    s
}

fn main() {
    let pool = with_parts(Box::new(Direct(8080)));
    println!("{:?}", pool.connector);
    println!("{:?}", pool.connector.connect(None).map(|t| t.name()));
    println!("{:?}", pool.connector.connect(Some(())).map(|t| t.name()));
    let m = Meter(7);
    println!("{}", scaled(&m).scale(3));
}
