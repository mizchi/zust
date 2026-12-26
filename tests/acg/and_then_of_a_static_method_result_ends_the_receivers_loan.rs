// `kx.hybrid_component().and_then(|(name, _)| config.find(name))`: the closure's result is a method's `'static`
// reference, which holds nothing of the borrow of kx the receiver holds, so kx moves afterwards (rustls's
// `KeyShares::initial`)
trait Kx {
    fn hybrid_component(&self) -> Option<(u16, &[u8])> {
        None
    }
    fn name(&self) -> u16;
}

struct Hybrid(u16, Vec<u8>);

impl Kx for Hybrid {
    fn hybrid_component(&self) -> Option<(u16, &[u8])> {
        Some((self.0, &self.1))
    }
    fn name(&self) -> u16 {
        self.0
    }
}

struct Plain(u16);

impl Kx for Plain {
    fn name(&self) -> u16 {
        self.0
    }
}

trait Group {
    fn name(&self) -> u16;
}

struct G(u16);

impl Group for G {
    fn name(&self) -> u16 {
        self.0
    }
}

static GROUPS: [G; 3] = [G(1), G(2), G(3)];

struct Config {
    limit: u16,
}

impl Config {
    fn find(&self, name: u16) -> Option<&'static dyn Group> {
        GROUPS.iter().find(|g| g.name() == name && name <= self.limit).map(|g| g as &dyn Group)
    }
}

struct Share {
    kx: Box<dyn Kx>,
    component: Option<&'static dyn Group>,
}

fn main() {
    let config = Config { limit: 2 };
    let mut shares = Vec::new();
    for i in 0..4u16 {
        let kx: Box<dyn Kx> = if i % 2 == 0 { Box::new(Hybrid(i, vec![1, 2])) } else { Box::new(Plain(i)) };
        let component = match kx.hybrid_component().and_then(|(name, _)| config.find(name)) {
            Some(component) if component.name() > 0 => Some(component),
            _ => None,
        };
        shares.push(Share { kx, component });
    }
    for share in &shares {
        println!("{} {:?}", share.kx.name(), share.component.map(|c| c.name()));
    }
}
