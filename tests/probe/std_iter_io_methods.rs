// std methods the prelude gained for the std API coverage: str's r* searches, slice splits, collections, Peekable,
// CString, io, sync
use std::collections::{BinaryHeap, LinkedList, VecDeque};
use std::ffi::CString;
use std::io::{BufRead, BufReader, Cursor, LineWriter, Read, Write};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Condvar, Mutex, Once};
use std::time::Duration;

fn strs() {
    let s = "a-b-c-";
    println!("{:?}", s.rmatches('-').collect::<Vec<_>>());
    println!("{:?}", "abcab".rmatch_indices("ab").collect::<Vec<_>>());
    println!("{:?}", s.rsplit_terminator('-').collect::<Vec<_>>());
    println!("{:?}", "é!".escape_unicode().collect::<String>());
    let mut t = String::from("abc");
    t.extend_from_within(1..);
    println!("{}", t);
    let lines: std::str::Lines<'_> = "x\ny".lines();
    println!("{:?}", lines.collect::<Vec<_>>());
}

fn slices() {
    let v = [1, 2, 0, 3, 0, 4];
    println!("{:?}", v.rsplitn(2, |x| *x == 0).collect::<Vec<_>>());
    let mut w = v;
    for part in w.splitn_mut(2, |x| *x == 0) {
        part.reverse();
    }
    println!("{:?}", w);
    let mut w = v;
    for part in w.rsplit_mut(|x| *x == 0) {
        if let Some(first) = part.first_mut() {
            *first *= 10;
        }
    }
    println!("{:?}", w);
    let mut w = v;
    println!("{:?}", w.split_inclusive_mut(|x| *x == 0).map(|p| p.len()).collect::<Vec<_>>());
    println!("{:?}", w.rsplitn_mut(3, |x| *x == 0).map(|p| p.len()).collect::<Vec<_>>());
    let runs = [1, 1, 2, 3, 3, 3];
    println!("{:?}", runs.chunk_by(|a, b| a == b).collect::<Vec<_>>());
    let mut runs2 = runs;
    for c in runs2.chunk_by_mut(|a, b| a == b) {
        c[0] = 0;
    }
    println!("{:?}", runs2);
    let (mut a, mut b) = ([1, 2], [3, 4]);
    a.swap_with_slice(&mut b);
    println!("{:?} {:?}", a, b);
}

fn collections() {
    let mut h = BinaryHeap::from(vec![5, 1, 8, 3, 2]);
    h.retain(|x| x % 2 == 1);
    println!("{:?}", h.peek());
    let mut d: Vec<i32> = h.drain().collect();
    d.sort();
    println!("{:?} {}", d, h.len());
    let mut l: LinkedList<i32> = LinkedList::new();
    *l.push_back_mut(1) += 10;
    *l.push_front_mut(2) += 20;
    for x in l.iter_mut() {
        *x += 1;
    }
    println!("{:?}", l.iter().collect::<Vec<_>>());
    let mut q: VecDeque<i32> = VecDeque::new();
    q.push_back(1);
    q.push_back(2);
    q.push_front(0);
    let (front, back) = q.as_mut_slices();
    for x in front.iter_mut().chain(back.iter_mut()) {
        *x *= 3;
    }
    println!("{:?}", q);
    let r = Rc::new(String::from("rc"));
    let r2 = r.clone();
    println!("{} {}", Rc::unwrap_or_clone(r), Rc::unwrap_or_clone(r2));
    println!("{}", Arc::unwrap_or_clone(Arc::new(7)));
}

fn iters() {
    let mut p = vec![1, 2, 3].into_iter().peekable();
    if let Some(x) = p.peek_mut() {
        *x = 10;
    }
    println!("{:?}", p.next_if_map(|x| if x > 5 { Ok(x * 2) } else { Err(x) }));
    println!("{:?}", p.next_if_map(|x| if x > 5 { Ok(x * 2) } else { Err(x) }));
    println!("{:?}", p.next_if_map_mut(|x| { *x += 1; Some(*x) }));
    println!("{:?}", p);
    let mut it = vec![1, 2, 3].into_iter();
    it.next();
    it.as_mut_slice()[0] = 9;
    println!("{:?} {:?}", it.as_slice(), it);
    let mut once = std::iter::once_with(|| 5);
    println!("{:?} {:?}", once.next(), once.next());
}

fn cstrings() {
    let c = CString::new("hi").unwrap();
    let raw = c.into_raw();
    let back = unsafe { CString::from_raw(raw) };
    println!("{:?}", back.into_string());
    println!("{:?}", CString::from_vec_with_nul(b"ab\0".to_vec()));
    let e = CString::from_vec_with_nul(b"a\0b\0".to_vec()).unwrap_err();
    println!("{} {:?}", e, e.as_bytes());
    println!("{}", CString::from_vec_with_nul(b"ab".to_vec()).unwrap_err());
    let bad = unsafe { CString::from_vec_unchecked(vec![0xffu8, 0x41]) };
    let err = bad.into_string().unwrap_err();
    let msg = err.to_string();
    println!("{} {:?}", msg, err.into_cstring().as_bytes());
}

fn io() {
    let mut r = BufReader::with_capacity(4, Cursor::new(b"abcdefgh".to_vec()));
    let mut b = [0u8; 2];
    r.read_exact(&mut b).unwrap();
    r.seek_relative(1).unwrap();
    r.read_exact(&mut b).unwrap();
    println!("{:?}", std::str::from_utf8(&b));
    r.seek_relative(-3).unwrap();
    r.read_exact(&mut b).unwrap();
    println!("{:?}", std::str::from_utf8(&b));
    r.seek_relative(3).unwrap();
    println!("{:?}", r.fill_buf().unwrap());
    let mut lw = LineWriter::new(Vec::new());
    lw.write_all(b"one\ntwo").unwrap();
    println!("{:?}", String::from_utf8(lw.into_inner().unwrap()));
    let (v, rest) = std::io::BufWriter::new(Vec::new()).into_parts();
    println!("{:?} {:?}", v, rest.map(|b| b.len()).ok());
    println!("{:?}", std::io::read_to_string(&b"text"[..]));
    let mut e = std::io::empty();
    let mut s = String::new();
    println!("{:?} {:?}", e.read_to_string(&mut s), e.write(b"xyz"));
    let mut err = std::io::Error::new(std::io::ErrorKind::Other, "boom");
    println!("{}", err.get_mut().map(|e| e.to_string()).unwrap_or_default());
}

fn sync() {
    let (tx, rx) = mpsc::sync_channel(1);
    println!("{:?}", tx.try_send(1));
    println!("{:?}", tx.try_send(2));
    println!("{:?}", rx.recv());
    drop(rx);
    println!("{:?}", tx.try_send(3));
    static O: Once = Once::new();
    O.call_once(|| ());
    O.wait();
    println!("{}", O.is_completed());
    let pair = Arc::new((Mutex::new(false), Condvar::new()));
    let p2 = pair.clone();
    let h = std::thread::spawn(move || {
        *p2.0.lock().unwrap() = true;
        p2.1.notify_all();
    });
    let (g, res) = pair.1.wait_timeout_while(pair.0.lock().unwrap(), Duration::from_secs(5), |ready| !*ready).unwrap();
    println!("{} {}", *g, res.timed_out());
    drop(g);
    h.join().unwrap();
    thread_local!(static N: std::cell::Cell<i32> = std::cell::Cell::new(1));
    N.update(|n| n + 41);
    println!("{}", N.get());
}

fn main() {
    strs();
    slices();
    collections();
    iters();
    cstrings();
    io();
    sync();
}
