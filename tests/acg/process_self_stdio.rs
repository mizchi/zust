use std::io::{self, Read, Write};
use std::process::{Command, Stdio};

fn main() {
    if std::env::args().len() > 1 {
        let mut stream = io::stdin();
        let mut first = String::new();
        assert_eq!(stream.read_line(&mut first).unwrap(), 6);
        assert_eq!(first, "first\n");
        // The parent keeps its input pipe open while it waits for this short read.
        let mut data = [0; 32];
        let count = stream.read(&mut data).unwrap();
        assert!(count > 0 && count <= 3);
        stream.read_exact(&mut data[count..3]).unwrap();
        assert_eq!(&data[..3], &[255, 0, 10]);
        let mut output = io::stdout();
        output.write_all(b"y").unwrap();
        output.flush().unwrap();
        assert!(stream.read_line(&mut first).is_err());
        assert_eq!(first, "first\n");
        let mut rest = String::new();
        assert_eq!(stream.read_to_string(&mut rest).unwrap(), 5);
        assert_eq!(rest, "last\n");
        return;
    }

    let executable = std::env::current_exe().unwrap();
    let mut child = Command::new(executable)
        .arg("child")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    input.write_all(b"first\n\xff\0\n").unwrap();
    let mut ack = [0];
    output.read_exact(&mut ack).unwrap();
    assert_eq!(ack, [b'y']);
    input.write_all(b"\xff\nlast\n").unwrap();
    drop(input);
    assert!(child.wait().unwrap().success());
}
