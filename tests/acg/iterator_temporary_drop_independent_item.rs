struct Decoder { remaining: usize }
struct Packet<'a>(&'a [u8]);
struct Messages<'a, 'b> { decoder: &'a mut Decoder, bytes: &'b [u8] }
impl Decoder {
    fn messages<'a, 'b>(&'a mut self, bytes: &'b [u8]) -> Messages<'a, 'b> {
        Messages { decoder: self, bytes }
    }
    fn done(&self) -> bool { self.remaining == 11 }
}
impl<'b> Iterator for Messages<'_, 'b> {
    type Item = (Packet<'b>, usize);
    fn next(&mut self) -> Option<Self::Item> {
        if self.decoder.remaining == 0 { return None; }
        self.decoder.remaining -= 1;
        Some((Packet(self.bytes), 1))
    }
}
impl Drop for Messages<'_, '_> {
    fn drop(&mut self) { self.decoder.remaining += 10; }
}
struct Core { decoder: Decoder, aligned: bool }
impl Core {
    fn next<'b>(&mut self, bytes: &'b mut [u8], discard: &mut usize) -> Option<Packet<'b>> {
        let packet = self.decoder.messages(bytes).next().map(|(packet, n)| {
            *discard += n;
            packet
        });
        self.aligned = self.decoder.done();
        packet
    }
}
fn main() {
    let mut core = Core { decoder: Decoder { remaining: 2 }, aligned: false };
    let mut bytes = [32u8];
    let mut discard = 0;
    let packet = core.next(&mut bytes, &mut discard).unwrap();
    assert!(core.aligned);
    assert_eq!(core.decoder.remaining, 11);
    assert_eq!(packet.0[0], 32);
    assert_eq!(discard, 1);
}
