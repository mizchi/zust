//! The dependency fn bodies a workspace crate's build leaves out.
//!
//! A crate's build reads its dependencies' interfaces whole, but compiles the bodies of only the generic fns it calls.
//! After a build, the bodies of the dependency fns no compiled fn called or referenced are recorded
//! (`<crate>.bodies`, next to the crate's object). The next build of the crate replaces those bodies with
//! `stub::DROPPED_BODY` before the text is prepared (Session::ws_source), so that every stage reads less. A fn the
//! crate's code starts calling makes that build fail; it is then built again with every body
//! (Session::build_one), and the record is written again.
//!
//! A fn is placed by its dependency's name, the line of its `fn` in the dependency's interface text, and its number
//! among the fns of that line (stub::drop_bodies_with_spans), in the whole text: the reach prunes more or less of it
//! from one build to the next, the place stays that fn's (stub::fns_after_prune, DepFns). The places of a dependency
//! count only while its interface text is the one they were recorded from: the record keeps each one's fingerprint.
//! `ZUSTC_DROP_BODIES=0` turns it off.

use super::*;

/// The bodies to leave out of one crate's dependencies, by the dependency's name
#[derive(Clone, Debug, Default)]
pub(super) struct BodyRecord {
    pub(super) deps: FxMap<String, DepBodies>,
}

/// One dependency's: the fingerprint of the interface text the places were recorded from, the places of the bodies to
/// leave out (place()), and those of the bodies a build left out and needed (kept from then on: one read without
/// being compiled, as the body of a fn whose `impl Trait` it returns is). `keep_all`: such a build's error was not
/// in a body it left out
#[derive(Clone, Debug, Default)]
pub(super) struct DepBodies {
    pub(super) fp: Key,
    pub(super) drop: FxSet<u64>,
    pub(super) keep: FxSet<u64>,
    pub(super) keep_all: bool,
    /// (a build's, not written: the places of the fns with a body its source had, left out or not. One not there
    /// (pruned: the reach reads only the signatures of the fns whose bodies are left out) stays left out (settle))
    pub(super) present: FxSet<u64>,
}

/// How many bodies of one dependency may be found needed before none of its bodies is left out
const MAX_KEEP: usize = 16;

/// A dependency's fns in a crate's source (ws_source): the places of those its pruned text has, in the text's order
/// (the n-th of a line there is that line's n-th here), and of those whose bodies it leaves out, each with the line
/// (of the dependency's text) its stand-in is on
#[derive(Clone, Debug, Default)]
pub(crate) struct DepFns {
    pub(crate) present: Vec<u64>,
    pub(crate) dropped: Vec<(u32, u64)>,
}

impl DepFns {
    /// The place of the fn that is the `o`-th of `line` in the pruned text
    pub(crate) fn place_of(&self, line: u32, o: usize) -> Option<u64> {
        let from = self.present.partition_point(|&p| (p >> 32) < line as u64);
        self.present.get(from + o).copied().filter(|&p| p >> 32 == line as u64)
    }
}

/// The number of the body left out that an error at `line`:`col` (of the prepared source src, 1-based) is at, among
/// those whose stand-ins (stub::DROPPED_BODY) are on the line: None when the error is at none
pub(super) fn dropped_at(src: &str, line: usize, col: usize) -> Option<usize> {
    let text = src.split('\n').nth(line.checked_sub(1)?)?;
    let at = text.char_indices().nth(col.checked_sub(1)?).map(|(b, _)| b)?;
    text[at..].starts_with(crate::stub::DROPPED_BODY).then(|| text[..at].matches(crate::stub::DROPPED_BODY).count())
}

/// An error's line and column (`line:col: message`)
pub(super) fn err_at(e: &str) -> Option<(usize, usize)> {
    let line = err_line(e)?;
    let rest = &e[e.find(':')? + 1..];
    let d = rest.find(|c: char| !c.is_ascii_digit())?;
    (d > 0 && rest[d..].starts_with(':')).then(|| rest[..d].parse().ok().map(|c| (line, c))).flatten()
}

/// A crate's record of the bodies its checks needed (BodyRecord::with_kept), beside the builds' `<crate>.bodies`
pub(super) fn check_keeps_path(out_dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    out_dir.join(format!("{name}.check-bodies").as_str())
}

/// The record's first line (another one, from another version, is read as empty)
const HEADER: &str = "zust dropped bodies 2";

/// A fn's place as a key: the line of its `fn` (0-based, in its dependency's interface text) and its number on the line
pub(super) fn place(line: u32, ordinal: u32) -> u64 {
    (line as u64) << 32 | ordinal as u64
}

/// Whether builds leave out bodies (`ZUSTC_DROP_BODIES=0` turns it off)
pub(super) fn enabled() -> bool {
    std::env::var_os("ZUSTC_DROP_BODIES").is_none_or(|v| v != "0")
}

/// The fingerprint of a dependency's interface text
pub(super) fn text_fp(t: &str) -> Key {
    let mut h = KeyHasher::new();
    h.add("bodies-2");
    h.add(&crate::key::text_key(t.as_bytes()));
    h.finish()
}

/// The line (of the combined source) an error of the analysis or the codegen is at: `line:col: message`
pub(super) fn err_line(e: &str) -> Option<usize> {
    let d = e.find(|c: char| !c.is_ascii_digit())?;
    (d > 0 && e[d..].starts_with(':')).then(|| e[..d].parse().ok()).flatten()
}

/// Whether a build that left bodies out and failed with an error at the combined source's `line` may have needed
/// one: an error not in the crate's own `own_lines` lines (in a dependency's, where a body left out is, or at no
/// line). An error in the crate's own lines is its own: the bodies left out are not compiled, and those it reads
/// without compiling (stub::drop_bodies_with_spans) are kept, so it is the error a build with every body gives, shown
/// without building again
pub(super) fn may_need_a_body(line: Option<usize>, own_lines: usize) -> bool {
    line.is_none_or(|l| l > own_lines)
}

impl BodyRecord {
    /// The record at p (empty when there is none or it cannot be read)
    pub(super) fn read(p: &std::path::Path) -> BodyRecord {
        let mut rec = BodyRecord::default();
        let Ok(t) = std::fs::read_to_string(p) else { return rec };
        let mut lines = t.lines();
        if lines.next() != Some(HEADER) {
            return rec;
        }
        let mut cur: Option<&mut DepBodies> = None;
        for l in lines {
            if let Some(h) = l.strip_prefix('=') {
                let mut f = h.split('\t');
                cur = match (f.next(), f.next().and_then(|x| u128::from_str_radix(x, 16).ok())) {
                    (Some(name), Some(fp)) => Some(rec.deps.entry(name.to_string()).or_insert(DepBodies { fp, ..DepBodies::default() })),
                    _ => None,
                };
                continue;
            }
            let Some(d) = cur.as_deref_mut() else { continue };
            let (kept, l) = match l.strip_prefix('!') {
                Some(r) => (true, r),
                None => (false, l),
            };
            if kept && l == "*" {
                d.keep_all = true;
                continue;
            }
            let mut f = l.split('\t');
            if let (Some(line), Some(o)) = (f.next().and_then(|x| x.parse().ok()), f.next().and_then(|x| x.parse().ok())) {
                if kept { &mut d.keep } else { &mut d.drop }.insert(place(line, o));
            }
        }
        rec
    }

    /// The record a zago check reads: the builds' with the bodies its checks found they needed kept (`keeps`, the
    /// crate's `<crate>.check-bodies`, written by the checks alone (check_one): a check reads every own fn, the dead
    /// ones a build does not compile too, and the dependency fns they call)
    pub(super) fn with_kept(mut self, keeps: &BodyRecord) -> BodyRecord {
        for (name, d) in &mut self.deps {
            if let Some(k) = keeps.deps.get(name).filter(|k| k.fp == d.fp) {
                d.keep_all |= k.keep_all;
                if d.keep_all {
                    d.drop.clear();
                }
                d.drop.retain(|p| !k.keep.contains(p));
            }
        }
        self
    }

    /// `other`'s kept bodies added to this record's (of a dependency whose text changed: those of the new text alone)
    pub(super) fn add_keeps(&mut self, other: &BodyRecord) {
        for (name, n) in &other.deps {
            let d = self.deps.entry(name.clone()).or_insert_with(|| DepBodies { fp: n.fp, ..DepBodies::default() });
            if d.fp != n.fp {
                *d = DepBodies { fp: n.fp, ..DepBodies::default() };
            }
            d.keep_all |= n.keep_all;
            d.keep.extend(n.keep.iter().copied());
        }
    }

    /// The places of the bodies to leave out of the dependency `name`, if its interface text (of fingerprint fp) is
    /// the one they were recorded from
    pub(super) fn places(&self, name: &str, fp: Key) -> Option<&FxSet<u64>> {
        self.deps.get(name).filter(|d| d.fp == fp && !d.keep_all && !d.drop.is_empty()).map(|d| &d.drop)
    }

    /// A build that left out this record's bodies failed and succeeded with all of them, at `line` (of the combined
    /// source, whose dependencies' texts start at `ranges`' lines, as `deps` names them): the bodies that left out
    /// may have made the error, kept from then on. The one the error is at when it is at a stand-in (`nth`: its number
    /// among those of the line, dropped_at; `fns`: what each dependency's text left out); else those whose `fn` is on
    /// the last line with one before `line`, in its dependency (the error of a body left out is in its first line); all
    /// the bodies of every dependency when the error is not in a dependency's lines
    pub(super) fn needed(&self, line: Option<usize>, nth: Option<usize>, deps: &[String], ranges: &[(u32, u32, Vec<usize>, u32)], fns: &[DepFns]) -> BodyRecord {
        let mut out = BodyRecord::default();
        let at = line.and_then(|l| ranges.iter().position(|r| (r.0 as usize) <= l && l < r.1 as usize).map(|k| (k, l - ranges[k].0 as usize)));
        for (name, d) in &self.deps {
            let mut n = DepBodies { fp: d.fp, ..DepBodies::default() };
            match at {
                Some((k, l)) if deps.get(k) == Some(name) => {
                    let exact = nth.and_then(|q| fns.get(k)?.dropped.iter().filter(|&&(bl, _)| bl as usize == l).nth(q).map(|&(_, p)| p));
                    if let Some(p) = exact.filter(|p| d.drop.contains(p)) {
                        n.keep.insert(p);
                    } else {
                        let last = d.drop.iter().map(|&p| p >> 32).filter(|&pl| pl <= l as u64).max();
                        n.keep = d.drop.iter().copied().filter(|&p| Some(p >> 32) == last).collect();
                        n.keep_all = last.is_none();
                    }
                }
                Some(_) => {}
                None => n.keep_all = !d.drop.is_empty(),
            }
            out.deps.insert(name.clone(), n);
        }
        out
    }

    /// The record of a build (the bodies it reached none of) made the one to write, from the record the build read
    /// (`old`) and the bodies it found it needed (`needed`). For a dependency whose interface text is the one `old`
    /// was recorded from, the bodies to leave out are only those `old` left out too: the set only shrinks, so that a
    /// build after it reads the same text and selects the same prelude items, its fns' keys those of the fns the last
    /// one compiled (an edit that stops calling a fn would otherwise change them all). The bodies `old` and `needed`
    /// keep are kept
    pub(super) fn settle(&mut self, old: &BodyRecord, needed: &BodyRecord) {
        for (name, d) in &mut self.deps {
            if let Some(o) = old.deps.get(name).filter(|o| o.fp == d.fp) {
                d.drop.retain(|p| o.drop.contains(p));
                let present = &d.present;
                let absent: Vec<u64> = o.drop.iter().copied().filter(|p| !present.contains(p)).collect();
                d.drop.extend(absent);
                d.keep_all |= o.keep_all;
                d.keep.extend(o.keep.iter().copied());
            }
            if let Some(n) = needed.deps.get(name).filter(|n| n.fp == d.fp) {
                d.keep_all |= n.keep_all;
                d.keep.extend(n.keep.iter().copied());
            }
            // (a dependency whose bodies keep being needed one after another: none of them left out)
            d.keep_all |= d.keep.len() > MAX_KEEP;
            let keep = &d.keep;
            d.drop.retain(|p| !keep.contains(p));
        }
    }

    /// Writes the record to p (whole or not at all: a build that stops part way leaves the record before it)
    pub(super) fn write(&self, p: &std::path::Path) {
        let mut out = String::from(HEADER);
        out.push('\n');
        let mut names: Vec<&String> = self.deps.keys().collect();
        names.sort();
        let sorted = |s: &FxSet<u64>| {
            let mut v: Vec<u64> = s.iter().copied().collect();
            v.sort_unstable();
            v
        };
        for name in names {
            let d = &self.deps[name];
            out.push_str(&format!("={name}\t{:032x}\n", d.fp));
            if d.keep_all {
                out.push_str("!*\n");
                continue;
            }
            for x in sorted(&d.keep) {
                out.push_str(&format!("!{}\t{}\n", x >> 32, x & 0xffff_ffff));
            }
            for x in sorted(&d.drop) {
                out.push_str(&format!("{}\t{}\n", x >> 32, x & 0xffff_ffff));
            }
        }
        let tmp = p.with_extension("bodies.tmp");
        let _ = crate::fsw::replace(tmp.as_path(), p, out);
    }
}

#[cfg(feature = "build")]
impl Session {
    /// After a workspace crate's codegen: the record of the dependency fns with a body that no compiled fn called or
    /// referenced (its calls, its vtables' slots, the fn pointers in its data), for the next build to leave out
    /// (CrateCtx::body_record). Which of them are kept anyway is stub::drop_bodies_with_spans's
    pub(super) fn record_bodies(&mut self, a: &Analysis, insts: &Insts, blobs: &FxMap<u32, Blob>) {
        use crate::lexer::ItemKind;
        let Some(fps) = &self.ctx.dep_fps else { return };
        if self.ctx.dep_ranges.is_empty() {
            return;
        }
        let items = &a.items;
        let n = items.len().min(a.prog.prelude_from as usize);
        let mut reached = vec![false; n];
        let mut mark = |f: u32| {
            if let Some(&Some(ii)) = a.prog.item_of.get(insts.body_of(f) as usize) {
                if let Some(x) = reached.get_mut(ii as usize) {
                    *x = true;
                }
            }
        };
        for (&id, b) in blobs {
            mark(id);
            for f in super::build::blob_fns(b) {
                if f != u32::MAX && crate::acg::vt_lit(f).is_none() && (f as usize) < a.prog.names.len() {
                    mark(f);
                }
            }
        }
        let src = &a.src;
        let word = |&(s0, e0): &(u32, u32)| src.get(s0 as usize..e0 as usize).unwrap_or("");
        let marks = &a.hoist_marks;
        // (each dependency fn item's line (of its `fn`, in the combined source) and place in it; an item moved out
        // of a fn's body is not one (the interface text has it in the body))
        let mut on_line: FxMap<usize, Vec<(usize, usize)>> = FxMap::default();
        for (ii, it) in items.iter().enumerate().take(n) {
            if !a.ext_items.get(ii).copied().unwrap_or(false) || !matches!(it.kind, ItemKind::Normal | ItemKind::ImplMember(_) | ItemKind::TraitMember(_)) {
                continue;
            }
            if crate::prep::hoisted_at(marks, it.line).is_some() {
                continue;
            }
            // (`fn` and a name: `fn(u8)` is a type)
            let Some(w) = it.idents.iter().find(|w| word(w) == "fn" && src.get(w.1 as usize..).is_some_and(|r| r.trim_start().starts_with(|c: char| c.is_alphabetic() || c == '_'))) else { continue };
            let pos = w.0 as usize;
            let line = it.line + src.get(it.start..pos).map_or(0, |t| t.matches('\n').count());
            on_line.entry(line).or_default().push((pos, ii));
        }
        let mut rec = BodyRecord::default();
        for (line, mut v) in on_line {
            v.sort_unstable();
            for (o, &(_, ii)) in v.iter().enumerate() {
                let Some(k) = self.ctx.dep_ranges.iter().position(|r| (r.0 as usize) <= line && line < r.1 as usize) else { continue };
                let (Some(name), Some(Some(fp))) = (self.ctx.deps.get(k), fps.get(k)) else { continue };
                let at = self.ctx.dep_ranges[k].0 as usize;
                let d = rec.deps.entry(name.clone()).or_insert(DepBodies { fp: *fp, ..DepBodies::default() });
                // (its place in the dependency's whole text: the o-th fn of the line here is the line's o-th in the pruned
                // text, which lacks the fns the reach did not reach)
                let Some(x) = self.ctx.dep_fns.get(k).and_then(|f| f.place_of((line - at) as u32, o)) else { continue };
                d.present.insert(x);
                if reached[ii] || !src.get(items[ii].start..items[ii].end).unwrap_or("").trim_end().ends_with('}') {
                    continue;
                }
                d.drop.insert(x);
            }
        }
        // (a dependency none of whose bodies is left out: its fingerprint, so that the next build reads it as recorded)
        for (k, fp) in fps.iter().enumerate() {
            if let (Some(fp), Some(name)) = (fp, self.ctx.deps.get(k)) {
                rec.deps.entry(name.clone()).or_insert(DepBodies { fp: *fp, ..DepBodies::default() });
            }
        }
        self.ctx.body_record = Some(rec);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dep(fp: &str, drop: &[(u32, u32)]) -> DepBodies {
        DepBodies { fp: text_fp(fp), drop: drop.iter().map(|&(l, o)| place(l, o)).collect(), ..DepBodies::default() }
    }

    #[test]
    fn record_round_trip() {
        let dir = std::env::temp_dir().join(format!("zust-bodies-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("app.bodies");
        let mut rec = BodyRecord::default();
        rec.deps.insert("serde".into(), dep("a", &[(3, 0), (3, 2), (70, 1)]));
        let mut m = dep("b", &[(1, 0)]);
        m.keep.insert(place(9, 0));
        rec.deps.insert("memchr".into(), m);
        rec.deps.insert("itoa".into(), DepBodies { fp: text_fp("c"), keep_all: true, ..DepBodies::default() });
        rec.write(&p);
        let back = BodyRecord::read(&p);
        assert_eq!(back.places("serde", text_fp("a")).map(|s| s.len()), Some(3));
        assert!(back.places("serde", text_fp("a")).unwrap().contains(&place(3, 2)));
        // (another text: its places count no more)
        assert!(back.places("serde", text_fp("a2")).is_none());
        assert!(back.places("memchr", text_fp("b")).is_some_and(|s| s.contains(&place(1, 0)) && !s.contains(&place(9, 0))));
        assert!(back.deps["memchr"].keep.contains(&place(9, 0)));
        assert!(back.places("itoa", text_fp("c")).is_none() && back.deps["itoa"].keep_all);
        // (a record of another version is empty)
        std::fs::write(&p, "zust dropped bodies 0\n=serde\t00\n3\t0\n").unwrap();
        assert!(BodyRecord::read(&p).deps.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A fn's place in its whole text from its number on its line in the pruned one; an error's stand-in by its
    /// number on its line
    #[test]
    fn places_and_stand_ins() {
        // (the line 3's fns 0 and 2 and line 7's 1 are in the pruned text)
        let f = DepFns { present: vec![place(3, 0), place(3, 2), place(7, 1)], dropped: vec![] };
        assert_eq!((f.place_of(3, 0), f.place_of(3, 1), f.place_of(3, 2), f.place_of(7, 0), f.place_of(5, 0)), (Some(place(3, 0)), Some(place(3, 2)), None, Some(place(7, 1)), None));
        let src = "fn main() {}\nfn a() { 0u8() } fn é() { 0u8() }\n";
        assert_eq!(dropped_at(src, 2, 10), Some(0));
        assert_eq!(dropped_at(src, 2, 27), Some(1));
        assert_eq!(dropped_at(src, 2, 4), None);
        assert_eq!(dropped_at(src, 9, 1), None);
    }

    /// A body left out and needed is kept by the records after it, while its dependency's text is the same
    #[test]
    fn needed_bodies_are_kept() {
        let mut used = BodyRecord::default();
        used.deps.insert("serde".into(), dep("a", &[(3, 0), (3, 1), (10, 0)]));
        used.deps.insert("memchr".into(), dep("b", &[(5, 0)]));
        // (serde's text from line 100 of the combined source, memchr's from 200)
        let ranges = vec![(100, 150, vec![], 0), (200, 260, vec![], 0)];
        let deps = vec!["serde".to_string(), "memchr".to_string()];
        // (the error two lines below serde's fns of line 3)
        let need = used.needed(Some(105), None, &deps, &ranges, &[]);
        assert_eq!(need.deps["serde"].keep.len(), 2);
        // (an error at the stand-in of a body left out: that one only)
        let fns = vec![DepFns { present: vec![], dropped: vec![(3, place(3, 0)), (3, place(3, 1)), (10, place(10, 0))] }, DepFns::default()];
        let exact = used.needed(Some(103), Some(1), &deps, &ranges, &fns);
        assert!(exact.deps["serde"].keep.len() == 1 && exact.deps["serde"].keep.contains(&place(3, 1)) && !exact.deps["serde"].keep_all);
        // (one the line does not have: the line's)
        assert_eq!(used.needed(Some(103), Some(5), &deps, &ranges, &fns).deps["serde"].keep.len(), 2);
        assert!(need.deps["memchr"].keep.is_empty() && !need.deps["memchr"].keep_all);
        // (the next build records the same bodies again; those needed stay in)
        let mut next = BodyRecord::default();
        next.deps.insert("serde".into(), dep("a", &[(3, 0), (3, 1), (10, 0)]));
        next.deps.insert("memchr".into(), dep("b", &[(5, 0)]));
        next.settle(&used, &need);
        assert_eq!(next.places("serde", text_fp("a")).map(|s| s.len()), Some(1));
        // (and after that, from the record it wrote)
        let mut third = BodyRecord::default();
        third.deps.insert("serde".into(), dep("a", &[(3, 0), (3, 1), (10, 0)]));
        third.settle(&next, &BodyRecord::default());
        assert_eq!(third.places("serde", text_fp("a")).map(|s| s.len()), Some(1));
        // (a body no longer reached is not left out while the text is the same: the set only shrinks)
        let mut more = BodyRecord::default();
        more.deps.insert("serde".into(), dep("a", &[(3, 0), (3, 1), (10, 0), (20, 0)]));
        more.settle(&third, &BodyRecord::default());
        assert!(more.places("serde", text_fp("a")).is_some_and(|s| s.len() == 1 && !s.contains(&place(20, 0))));
        // (a body the build's source did not have (its fn pruned: the reach reads only the signatures of the fns
        // whose bodies are left out) stays left out; one it had and called does not)
        let mut pruned = BodyRecord::default();
        let mut d = dep("a", &[(3, 1)]);
        d.present.extend([place(3, 0), place(3, 1)]);
        pruned.deps.insert("serde".into(), d);
        let mut old = BodyRecord::default();
        old.deps.insert("serde".into(), dep("a", &[(3, 0), (3, 1), (10, 0)]));
        pruned.settle(&old, &BodyRecord::default());
        let set = pruned.places("serde", text_fp("a")).unwrap();
        assert!(set.len() == 2 && set.contains(&place(10, 0)) && set.contains(&place(3, 1)) && !set.contains(&place(3, 0)));
        // (a new text of serde: its places are recorded afresh)
        let mut new_text = BodyRecord::default();
        new_text.deps.insert("serde".into(), dep("a2", &[(3, 0), (3, 1)]));
        new_text.settle(&next, &BodyRecord::default());
        assert_eq!(new_text.places("serde", text_fp("a2")).map(|s| s.len()), Some(2));
        // (an error in the crate's own lines: every dependency's bodies kept)
        let need = used.needed(Some(20), None, &deps, &ranges, &[]);
        assert!(need.deps.values().all(|d| d.keep_all));
        assert_eq!(err_line("105:8: cannot infer"), Some(105));
        assert_eq!(err_at("105:8: cannot infer"), Some((105, 8)));
        assert_eq!(err_at("105: cannot infer"), None);
        // (an error in the crate's own lines (here 1..=50) is its own; one in a dependency's, or at no line, may need
        // a body)
        assert!(!may_need_a_body(Some(20), 50));
        assert!(may_need_a_body(Some(105), 50));
        assert!(may_need_a_body(None, 50));
        assert_eq!(err_line("crate `x`: 105:8"), None);
    }

    #[test]
    fn checks_keep_what_they_needed() {
        // (the builds' record, and what the checks found they needed: of serde's text a, and of memchr's older text)
        let mut builds = BodyRecord::default();
        builds.deps.insert("serde".into(), dep("a", &[(3, 0), (3, 1), (10, 0)]));
        builds.deps.insert("memchr".into(), dep("b", &[(1, 0)]));
        builds.deps.insert("itoa".into(), dep("c", &[(2, 0)]));
        let mut keeps = BodyRecord::default();
        let mut found = BodyRecord::default();
        let mut s = DepBodies { fp: text_fp("a"), ..DepBodies::default() };
        s.keep.insert(place(3, 1));
        found.deps.insert("serde".into(), s);
        found.deps.insert("memchr".into(), DepBodies { fp: text_fp("b0"), keep_all: true, ..DepBodies::default() });
        found.deps.insert("itoa".into(), DepBodies { fp: text_fp("c"), keep_all: true, ..DepBodies::default() });
        keeps.add_keeps(&found);
        // (written and read back as the record is)
        let dir = std::env::temp_dir().join(format!("zust-check-bodies-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = check_keeps_path(&dir, "app");
        keeps.write(&p);
        let keeps = BodyRecord::read(&p);
        let _ = std::fs::remove_dir_all(&dir);
        let read = builds.clone().with_kept(&keeps);
        let set = read.places("serde", text_fp("a")).unwrap();
        assert!(set.len() == 2 && !set.contains(&place(3, 1)));
        // (memchr's keeps were of another text: its bodies are left out as the builds leave them out; itoa's are all kept)
        assert_eq!(read.places("memchr", text_fp("b")).map(|s| s.len()), Some(1));
        assert!(read.places("itoa", text_fp("c")).is_none());
        // (the builds' record is not changed by the checks')
        assert_eq!(builds.places("serde", text_fp("a")).map(|s| s.len()), Some(3));
        // (keeps of a new text replace those of the old one)
        let mut more = BodyRecord::default();
        more.deps.insert("serde".into(), DepBodies { fp: text_fp("a2"), keep: [place(5, 0)].into_iter().collect(), ..DepBodies::default() });
        let mut keeps = keeps;
        keeps.add_keeps(&more);
        assert!(keeps.deps["serde"].fp == text_fp("a2") && keeps.deps["serde"].keep.len() == 1);
    }
}
