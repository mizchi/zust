// str methods with a char set pattern (`[char; N]`, `&[char; N]`, `&[char]`) beyond split / find: rsplit, splitn,
// rsplitn, split_terminator, split_once, rsplit_once, replace and replacen (#2257), and rsplitn with each pattern
fn tail(s: &str) -> impl Iterator<Item = &str> + '_ {
    s.rsplit([':', ' '])
}

fn firsts<'a>(s: &'a str, set: &[char]) -> Vec<&'a str> {
    s.splitn(3, set).collect()
}

fn lasts<'a>(s: &'a str, set: &[char]) -> Vec<&'a str> {
    s.rsplitn(3, set).collect()
}

fn terms(s: &str) -> Vec<&str> {
    const SEPS: [char; 2] = [';', '\n'];
    s.split_terminator(SEPS).collect()
}

fn main() {
    let p = "a:b c:d";
    println!("{:?}", p.rsplit([':', ' ']).next());
    println!("{:?}", p.split_once([':', ' ']));
    println!("{:?}", p.rsplit_once([':', ' ']));
    println!("{:?}", p.splitn(2, [':', ' ']).next());
    println!("{:?}", p.split_terminator([':', ' ']).count());
    println!("{:?}", p.replace([':', ' '], "_"));
    println!("{:?}", p.replacen([':', ' '], "_", 1));
    println!("{:?}", p.rsplitn(2, ':').next());
    println!("{:?}", p.rsplit(&[':', ' ']).rev().collect::<Vec<_>>());
    println!("{:?}", p.splitn(0, [':', ' ']).collect::<Vec<_>>());
    println!("{:?}", p.splitn(9, [':', ' ']).collect::<Vec<_>>());
    println!("{:?}", p.rsplitn(3, [':', ' ']).collect::<Vec<_>>());
    println!("{:?}", p.rsplitn(2, "c:").collect::<Vec<_>>());
    println!("{:?}", p.rsplitn(2, |c: char| c == ' ').collect::<Vec<_>>());
    println!("{:?}", p.rsplitn(2, char::is_whitespace).collect::<Vec<_>>());
    println!("{:?} {:?}", p.rsplitn(1, ':').collect::<Vec<_>>(), p.rsplitn(0, ':').collect::<Vec<_>>());
    println!("{:?}", "a:b:".split_terminator([':', ' ']).collect::<Vec<_>>());
    println!("{:?} {:?}", "".split_terminator([':']).collect::<Vec<_>>(), ":".split_terminator(&[':']).collect::<Vec<_>>());
    println!("{:?} {:?}", "nothing".split_once([':', ' ']), "nothing".rsplit_once(&[':', ' ']));
    println!("{:?}", "é:ü x".split_once(['ü', ' ']));
    println!("{:?}", "a\nb\r\nc".replace(['\n', '\r'], " "));
    println!("{:?}", p.replacen(&[':', ' '][..], "--", 2));
    println!("{:?}", p.replacen(|c: char| c == ':', "=", 1));
    let owned = String::from("k=v; w=z");
    println!("{:?}", owned.split_once(['=', ';']));
    println!("{:?}", owned.rsplit(['=', ';', ' ']).collect::<Vec<_>>());
    println!("{:?}", owned.replace(['=', ';'], ""));
    println!("{:?}", owned.rsplitn(2, ' ').collect::<Vec<_>>());
    let set = ['>', ','];
    println!("{:?}", "Vec<u8>, x".split_once(set));
    println!("{:?}", " key : value ".trim().rsplit([':', ' ']).next());
    println!("{:?}", tail("x y:z").collect::<Vec<_>>());
    let seps: Vec<char> = vec![',', ';'];
    println!("{:?} {:?}", firsts("a,b;c,d", &seps), lasts("a,b;c,d", &seps[..]));
    println!("{:?}", terms("a;b\nc;"));
    let mut it = "1-2+3".rsplitn(2, ['-', '+']);
    println!("{:?} {:?} {:?}", it.next(), it.next(), it.next());
    let mut d = "a.b-c".rsplit(['.', '-']);
    println!("{:?} {:?}", d.next(), d.next_back());
    println!("{:?}", "path/to/file.rs".rsplitn(2, "/to/").last());
}
