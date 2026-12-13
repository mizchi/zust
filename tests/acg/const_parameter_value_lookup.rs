mod provider {
    pub enum ProtocolId { TLS12, TLS13 }
}

struct Flight<const TLS13: bool>;
fn send(ty: u8, secure: bool) -> bool { ty == 3 && secure }
impl<const TLS13: bool> Flight<TLS13> {
    fn finish(self) -> bool {
        send(match TLS13 { true => 3u8, false => 2u8 }, TLS13)
    }
}
fn main() {
    assert!(Flight::<true>.finish());
    assert!(!Flight::<false>.finish());
    assert!(matches!(provider::ProtocolId::TLS13, provider::ProtocolId::TLS13));
    println!("ok");
}
