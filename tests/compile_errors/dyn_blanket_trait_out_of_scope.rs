mod extension {
    pub trait WriteDocument: std::fmt::Write {
        fn separator(&mut self) -> std::fmt::Result {
            self.write_char('.')
        }
    }

    impl<W: std::fmt::Write> WriteDocument for W {}
}

fn write(mut writer: &mut dyn std::fmt::Write) {
    let _ = writer.separator();
}

fn main() {
    write(&mut String::new());
}
