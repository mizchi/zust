//! Speculative preprocessing of a workspace crate after an edit (PrepMemo::spec_record).
//!
//! A build keeps what the full preprocessing made of its crate's source (PrepRecord, `<crate>.pspec`). The next build
//! of an edited source predicts its result from that record: the lines the edit changed are taken as they are written
//! (most edits are a statement in a fn body, which no step rewrites), the others as the last build's result had them,
//! moved by the lines the edit added. The analysis goes on with the prediction while a thread preprocesses the source
//! in full; the session asks whether the two are the same (PrepMemo::finish_speculation) before it uses what the
//! analysis found, and analyzes again with the real result when they are not (PrepMemo::speculation_missed tells it
//! early). `ZUSTC_NO_PREP_SPEC=1` turns the prediction off.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use crate::macro_spans::{MacroSpans, ScopeOffsets};
use crate::prep::{HOIST_MARK, ModuleScopeSource, R};

/// What the full preprocessing of a crate's source made of it: its input (after file_start) and the spans it was
/// given, its marked text, the column shifts it added and its spans after it
#[derive(Clone, Debug)]
pub struct PrepRecord {
    pub(crate) key: u64,
    /// The source line limit for a verified preparation with no external
    /// reads or reports. A preparation of the whole input has no limit.
    pub(crate) pure_lines: Option<usize>,
    pub(crate) input: String,
    pub(crate) spans_in: Option<MacroSpans>,
    pub(crate) text: String,
    pub(crate) fix: Vec<(u32, u32, i32)>,
    pub(crate) spans_out: Option<MacroSpans>,
    /// The source module scopes are read in, when modules share lines with their items (Prep::module_scope_source)
    pub(crate) scope: Option<Box<ModuleScopeSource>>,
    /// What the passes to the modules' flattening made of the input, when the passes after them read nothing else of
    /// it (prep::prep_full_staged): the next build's prediction is verified in two stages beside each other
    pub(crate) mid: Option<Mid>,
    /// The renames std_renames made of the raw source that the input is (prep::std_renames_edits: each one's place in
    /// the input and its index in lexer::STD_RENAMES; none: the input is the raw source): the next build predicts its
    /// input from its raw source by them (predict_renamed). None when not known
    pub(crate) renames: Option<Vec<(u32, u8)>>,
    /// What the passes before the modules' flattening made of the input (prep::prep_to_flatten), as mid: the
    /// flattening is verified beside them on its prediction
    pub(crate) mid0: Option<Mid>,
}

/// The text, the column shifts and the spans after the passes to the modules' flattening (prep::prep_to_flattened)
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mid {
    pub(crate) text: String,
    pub(crate) fix: Vec<(u32, u32, i32)>,
    pub(crate) spans: Option<MacroSpans>,
}

/// What a full preparation made before the modules' flattening and after it (PrepRecord::mid0, PrepRecord::mid)
#[derive(Default)]
pub(crate) struct Mids {
    pub(crate) before: Option<Mid>,
    pub(crate) flattened: Option<Mid>,
}

const MAGIC: &[u8] = b"zust-pspec-6\n";

impl PrepRecord {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(MAGIC.len() + 64 + self.input.len() + self.text.len() + self.fix.len() * 12);
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&self.key.to_le_bytes());
        let put = |b: &mut Vec<u8>, s: &[u8]| {
            b.extend_from_slice(&(s.len() as u64).to_le_bytes());
            b.extend_from_slice(s);
        };
        let spans = |b: &mut Vec<u8>, s: &Option<MacroSpans>| match s {
            Some(s) => {
                b.push(1);
                put(b, &s.to_bytes());
            }
            None => b.push(0),
        };
        let fix_into = |b: &mut Vec<u8>, fix: &[(u32, u32, i32)]| {
            b.extend_from_slice(&(fix.len() as u64).to_le_bytes());
            for &(l, c, d) in fix {
                b.extend_from_slice(&l.to_le_bytes());
                b.extend_from_slice(&c.to_le_bytes());
                b.extend_from_slice(&d.to_le_bytes());
            }
        };
        let mid_into = |b: &mut Vec<u8>, mid: &Option<Mid>| match mid {
            Some(mid) => {
                b.push(1);
                put(b, mid.text.as_bytes());
                fix_into(b, &mid.fix);
                spans(b, &mid.spans);
            }
            None => b.push(0),
        };
        put(&mut b, self.input.as_bytes());
        spans(&mut b, &self.spans_in);
        put(&mut b, self.text.as_bytes());
        fix_into(&mut b, &self.fix);
        spans(&mut b, &self.spans_out);
        match &self.scope {
            Some(scope) => {
                b.push(1);
                put(&mut b, scope.source.as_bytes());
                let rounds = scope.offsets.rounds();
                b.extend_from_slice(&(rounds.len() as u64).to_le_bytes());
                for round in rounds {
                    b.extend_from_slice(&(round.len() as u64).to_le_bytes());
                    for &(end, shift) in round {
                        b.extend_from_slice(&(end as u64).to_le_bytes());
                        b.extend_from_slice(&(shift as i64).to_le_bytes());
                    }
                }
            }
            None => b.push(0),
        }
        mid_into(&mut b, &self.mid);
        match &self.renames {
            Some(renames) => {
                b.push(1);
                b.extend_from_slice(&(renames.len() as u64).to_le_bytes());
                for &(at, k) in renames {
                    b.extend_from_slice(&at.to_le_bytes());
                    b.push(k);
                }
            }
            None => b.push(0),
        }
        mid_into(&mut b, &self.mid0);
        b.extend_from_slice(&(self.pure_lines.unwrap_or(0) as u64).to_le_bytes());
        let checksum = crate::key::text_key(&b);
        b.extend_from_slice(&checksum.to_le_bytes());
        b
    }

    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let (b, stored) = b.split_at_checked(b.len().checked_sub(16)?)?;
        if stored != crate::key::text_key(b).to_le_bytes() { return None; }
        let mut b = b.strip_prefix(MAGIC)?;
        let take = |b: &mut &[u8], n: usize| -> Option<Vec<u8>> {
            let (x, rest) = (b.get(..n)?, b.get(n..)?);
            *b = rest;
            Some(x.to_vec())
        };
        let u64_of = |b: &mut &[u8]| -> Option<u64> { Some(u64::from_le_bytes(take(b, 8)?.try_into().ok()?)) };
        let u32_of = |b: &mut &[u8]| -> Option<u32> { Some(u32::from_le_bytes(take(b, 4)?.try_into().ok()?)) };
        let text = |b: &mut &[u8]| -> Option<String> {
            let n = usize::try_from(u64_of(b)?).ok()?;
            String::from_utf8(take(b, n)?).ok()
        };
        let spans = |b: &mut &[u8]| -> Option<Option<MacroSpans>> {
            match take(b, 1)?[0] {
                0 => Some(None),
                1 => {
                    let n = usize::try_from(u64_of(b)?).ok()?;
                    let (x, rest) = (b.get(..n)?, b.get(n..)?);
                    *b = rest;
                    Some(Some(MacroSpans::from_bytes(x)?))
                }
                _ => None,
            }
        };
        let fix_of = |b: &mut &[u8]| -> Option<Vec<(u32, u32, i32)>> {
            let n = usize::try_from(u64_of(b)?).ok()?;
            let mut fix = Vec::with_capacity(n.min(b.len() / 12));
            for _ in 0..n {
                fix.push((u32_of(b)?, u32_of(b)?, u32_of(b)? as i32));
            }
            Some(fix)
        };
        let key = u64_of(&mut b)?;
        let input = text(&mut b)?;
        let spans_in = spans(&mut b)?;
        let text_out = text(&mut b)?;
        let fix = fix_of(&mut b)?;
        let spans_out = spans(&mut b)?;
        let scope = match take(&mut b, 1)?[0] {
            0 => None,
            1 => {
                let source = text(&mut b)?;
                let n = usize::try_from(u64_of(&mut b)?).ok()?;
                let mut rounds = Vec::with_capacity(n.min(b.len() / 8));
                for _ in 0..n {
                    let m = usize::try_from(u64_of(&mut b)?).ok()?;
                    let mut round = Vec::with_capacity(m.min(b.len() / 16));
                    for _ in 0..m {
                        round.push((usize::try_from(u64_of(&mut b)?).ok()?, u64_of(&mut b)? as i64 as isize));
                    }
                    rounds.push(round);
                }
                Some(Box::new(ModuleScopeSource { source, offsets: ScopeOffsets::from_rounds(rounds) }))
            }
            _ => return None,
        };
        let mid_of = |b: &mut &[u8]| -> Option<Option<Mid>> {
            match take(b, 1)?[0] {
                0 => Some(None),
                1 => Some(Some(Mid { text: text(b)?, fix: fix_of(b)?, spans: spans(b)? })),
                _ => None,
            }
        };
        let mid = mid_of(&mut b)?;
        let renames = match take(&mut b, 1)?[0] {
            0 => None,
            1 => {
                let n = usize::try_from(u64_of(&mut b)?).ok()?;
                let mut renames = Vec::with_capacity(n.min(b.len() / 5));
                for _ in 0..n {
                    let at = u32_of(&mut b)?;
                    let k = take(&mut b, 1)?[0];
                    (usize::from(k) < crate::lexer::STD_RENAMES.len()).then_some(())?;
                    renames.push((at, k));
                }
                Some(renames)
            }
            _ => return None,
        };
        let mid0 = mid_of(&mut b)?;
        let lines = usize::try_from(u64_of(&mut b)?).ok()?;
        let pure_lines = (lines > 0).then_some(lines);
        // (in order, apart, each in the input)
        let len = |k: u8| crate::lexer::STD_RENAMES[usize::from(k)].2.len();
        let ok = renames.as_deref().is_none_or(|r| {
            r.windows(2).all(|w| w[0].0 as usize + len(w[0].1) <= w[1].0 as usize)
                && r.iter().all(|&(at, k)| input.len().checked_sub(at as usize).is_some_and(|left| left >= len(k)))
        });
        (b.is_empty() && ok).then_some(PrepRecord { key, pure_lines, input, spans_in, text: text_out, fix, spans_out, scope, mid, renames, mid0 })
    }
}

/// Whether spans can be kept in a record as to_text writes them: only the changes and locations are written
pub(crate) fn spans_recordable(s: Option<&MacroSpans>) -> bool {
    s.is_none_or(|s| !s.tracks_locations() && s.scope_offsets.is_none() && !s.has_proc_locations())
}

/// The full preprocessing's result: the marked text, the column shifts, the spans after it and the scope sources
pub(crate) type Real = R<(String, Vec<(u32, u32, i32)>, Option<MacroSpans>, Option<String>, Option<Box<ModuleScopeSource>>)>;

/// A prediction: the text, the column shifts, the spans after it and the module scopes' source
#[derive(Debug, PartialEq)]
pub(crate) struct Predicted {
    pub(crate) text: String,
    pub(crate) fix: Vec<(u32, u32, i32)>,
    pub(crate) spans: Option<MacroSpans>,
    pub(crate) scope: Option<Box<ModuleScopeSource>>,
}

/// std_renames' result predicted from a raw source (prep::guess_renamed), and the preparation of it predicted: the
/// raw source, and the prediction of the preparation's result (the record it was made from stays in PrepMemo::
/// spec_record, for the predictions of the stages' (start_split))
pub(crate) struct Guess {
    pub(crate) raw: String,
    pub(crate) predicted: Predicted,
}

/// The renames to verify beside the preparation (start, start_split): the raw source, and where to send its tokens
/// when std_renames reads them (the session's scans of the raw source read them too)
pub(crate) struct Stage0 {
    pub(crate) raw: String,
    pub(crate) tokens: std::sync::mpsc::Sender<Option<Arc<Vec<(u8, usize, usize)>>>>,
}

/// std_renames' renames of the source a preparation is given: known (none when not), or to verify (Stage0)
pub(crate) type Renames = Result<Option<Vec<(u32, u8)>>, Stage0>;

/// Lowers this thread's priority (nice ZUSTC_PREP_NICE, 10 when not set; 0: as it was): the verification's threads
/// give way to the analysis, which they need not finish before, when they are more than the cores
pub(crate) fn behind() {
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
            fn gettid() -> i32;
        }
        let nice = std::env::var("ZUSTC_PREP_NICE").ok().and_then(|v| v.parse::<i32>().ok()).unwrap_or(10);
        if nice != 0 {
            // (PRIO_PROCESS of a thread's id: that thread only)
            unsafe {
                setpriority(0, gettid() as u32, nice);
            }
        }
    }
}

/// The thread verifying the renames: std_renames of the raw source, and the raw source (Stage0's tokens sent)
type Stage0Thread = std::thread::JoinHandle<(String, Option<(String, Vec<(u32, u8)>)>)>;

fn start_stage0(renames: Renames) -> (Option<Vec<(u32, u8)>>, Option<Stage0Thread>) {
    match renames {
        Ok(given) => (given, None),
        Err(s0) => {
            let prof = std::env::var_os("ZUSTC_PREP_PROF").is_some();
            let h = std::thread::spawn(move || {
                behind();
                let t0 = prof.then(std::time::Instant::now);
                let toks = std::cell::OnceCell::new();
                let r = crate::prep::std_renames_edits(&s0.raw, &toks);
                let _ = s0.tokens.send(toks.into_inner());
                if let Some(t0) = t0 {
                    eprintln!("prep: the renames {:.1} ms", t0.elapsed().as_secs_f64() * 1e3);
                }
                (s0.raw, r)
            });
            (None, Some(h))
        }
    }
}

/// The renames' verification joined (given: the renames when none ran): Ok(the renames of src) when std_renames made
/// src of the raw source, Err(what it made, its renames) when not. (ZUSTC_PREP_SPEC0_MISS: the renames taken as not
/// predicted, for the tests of the preparation of the real ones)
fn renames_of(stage0: Option<Stage0Thread>, given: Option<Vec<(u32, u8)>>, src: &str) -> Result<Option<Vec<(u32, u8)>>, (String, Vec<(u32, u8)>)> {
    let Some(h) = stage0 else { return Ok(given) };
    let (raw, r) = match h.join() {
        Ok(x) => x,
        Err(p) => std::panic::resume_unwind(p),
    };
    let (text, renames) = r.unwrap_or((raw, vec![]));
    if text == src && std::env::var_os("ZUSTC_PREP_SPEC0_MISS").is_none() { Ok(Some(renames)) } else { Err((text, renames)) }
}

/// The verdict when std_renames made another source than the one predicted (src): the full preparation of that
/// one, the analysis's to take when it is done again
#[allow(clippy::too_many_arguments)]
fn verdict_of_renamed(
    key: u64, src: String, renames: Vec<(u32, u8)>, crates: &[String], cfg: Option<&crate::cfg::CfgSet>, spans_in: Option<MacroSpans>,
    scope_lines: Option<usize>, expanded: bool,
) -> Verdict {
    if std::env::var_os("ZUSTC_PREP_SPEC_LOG").is_some() {
        eprintln!("prep: the renames were not the prediction's");
    }
    let mut spans = spans_in.clone();
    let (mut fix, mut mids) = (vec![], Mids::default());
    let (p, clear) = recorded(|| crate::prep::prep_full_staged(&src, crates, &mut fix, cfg, spans.as_mut(), scope_lines, expanded, Some(&mut mids)));
    let real = real_of(p, fix, spans);
    verdict(false, clear, key, src, spans_in, real, mids, Some(renames))
}

pub(crate) struct Speculation {
    handle: std::thread::JoinHandle<Verdict>,
    /// 0 while the thread prepares, 1 when its result is the prediction, 2 when it is not
    status: Arc<AtomicU8>,
}

struct Verdict {
    same: bool,
    /// The real result for the analysis done again (None: done again in full where it runs, as the thread's
    /// preparation read something of the process's own that the analysis reads after it)
    real: Option<Real>,
    record: Option<PrepRecord>,
    /// The thread writing the record, when the session gave where it keeps it (written_early)
    record_write: Option<std::thread::JoinHandle<()>>,
}

/// v, its record written to write_to (the session's place for it, PrepMemo::spec_record_path) on a thread of its own
/// as soon as it is made: whole, to a temporary file then renamed, as the session's own writes are. A check that waits
/// for nothing else then does not wait for it after its analysis. (ZUSTC_SYNC_WRITES: here)
fn written_early(mut v: Verdict, write_to: Option<std::path::PathBuf>, lines: Option<usize>) -> Verdict {
    if v.same && let Some(rec) = &mut v.record {
        rec.pure_lines = Some(lines.unwrap_or(usize::MAX));
    }
    let Some(path) = write_to else { return v };
    let Some(rec) = v.record.take() else { return v };
    let write = move || {
        let tmp = std::path::PathBuf::from(format!("{}.{}", path.display(), std::process::id()));
        let _ = crate::fsw::replace(tmp.as_path(), path.as_path(), rec.to_bytes());
    };
    if std::env::var_os("ZUSTC_SYNC_WRITES").is_some() {
        write();
    } else {
        v.record_write = Some(std::thread::spawn(write));
    }
    v
}

/// The offset of line `line` (0-based) of text, or None past its last line
fn line_offset(text: &[u8], line: usize) -> Option<usize> {
    if line == 0 {
        return Some(0);
    }
    crate::newlines::after_nth(text, line)
}

/// The length of what a and b start with alike (compared a block at a time: the sources are a megabyte)
fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    let mut i = 0;
    while i + 256 <= n && a[i..i + 256] == b[i..i + 256] {
        i += 256;
    }
    while i < n && a[i] == b[i] {
        i += 1;
    }
    i
}

/// The length of what a and b end with alike
fn common_suffix(a: &[u8], b: &[u8]) -> usize {
    let n = a.len().min(b.len());
    let (a, b) = (&a[a.len() - n..], &b[b.len() - n..]);
    let mut i = 0;
    while i + 256 <= n && a[n - i - 256..n - i] == b[n - i - 256..n - i] {
        i += 256;
    }
    while i < n && a[n - i - 1] == b[n - i - 1] {
        i += 1;
    }
    i
}

fn digits(n: usize) -> usize {
    n.to_string().len()
}

/// Whether the words of an edit's lines are ones no preprocessing step reads as a declaration or rewrites as one
/// (an item, a `use`, an attribute, a raw name, a module path, `thread_local!`, `Output`): a prediction that takes
/// such lines as they are written would miss
fn plain_lines(text: &str) -> bool {
    const ITEM_WORDS: &[&str] = &[
        "fn", "struct", "enum", "union", "impl", "trait", "mod", "use", "type", "const", "static", "extern", "macro_rules", "macro",
        "thread_local", "Output", "crate", "super",
    ];
    if text.contains('#') || text.contains("self::") || text.contains("Self::") {
        return false;
    }
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            if ITEM_WORDS.contains(&&text[s..i]) {
                return false;
            }
        } else {
            if !b[i].is_ascii() {
                return false;
            }
            i += 1;
        }
    }
    true
}

/// Digits inside one literal in a plain let statement. Its digits do
/// not participate in name resolution or path rewriting. Keep the
/// line, byte column and spelling to require a verbatim passage
/// through flattening and hoisting, without moving any source offsets.
fn decimal_statement(src: &str, at: usize, end: usize) -> Option<(&str, usize, usize)> {
    let s = src.as_bytes();
    if at >= end || !s[at..end].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let from = memchr::memrchr(b'\n', &s[..at]).map_or(0, |i| i + 1);
    let to = end + memchr::memchr(b'\n', &s[end..]).unwrap_or(s.len() - end);
    let line = &src[from..to];
    let stmt = line.trim();
    if !stmt.starts_with("let ") || !stmt.ends_with(';') || !plain_lines(line)
        || stmt.contains(['!', '/', '{', '}', '\'', '[', ']'])
        || stmt[..stmt.len() - 1].contains(';')
    {
        return None;
    }
    if line.contains('"') {
        // A single plain string as the entire initializer, with its
        // delimiters, size and non-digit contents unchanged.
        let (left, literal) = stmt.strip_suffix("\";")?.split_once('"')?;
        let start = from + line.len() - line.trim_start().len() + left.len() + 1;
        if !left.trim_end().ends_with('=') || literal.contains(['"', '\\'])
            || at < start || end > start + literal.len()
        {
            return None;
        }
    } else {
        let start = at - s[from..at].iter().rev().take_while(|b| b.is_ascii_digit()).count();
        let limit = end + s[end..to].iter().take_while(|b| b.is_ascii_digit()).count();
        let lhs = src[from..start].trim_end();
        if !lhs.contains('=') || !lhs.ends_with(['=', '(', ',', '+', '-', '*', '%', '|', '&', '^']) {
            return None;
        }
        let suffix = &s[limit..to];
        let n = suffix.iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
        if !matches!(&suffix[..n], b"" | b"u8" | b"u16" | b"u32" | b"u64" | b"u128" | b"usize"
            | b"i8" | b"i16" | b"i32" | b"i64" | b"i128" | b"isize")
            || !matches!(suffix.get(n), Some(b';' | b',' | b')' | b' ' | b'\t'))
        {
            return None;
        }
    }
    // Exclude multiline comments and literals, attributes, and unexpanded
    // macro token trees that happen to contain statement-shaped text.
    let let_at = from + line.len() - line.trim_start().len();
    let toks = crate::lexer::tokenize_text(&s[..to]);
    let mut stack = vec![];
    let mut prev = &b""[..];
    let mut before = prev;
    for &(kind, lo, hi) in &toks {
        if lo == let_at {
            return (kind == 0 && hi == let_at + 3 && matches!(prev, b"{" | b";" | b"}")
                && !stack.is_empty() && stack.iter().all(|&block| block))
                .then(|| (line, crate::lexer::count_newlines(&s[..from]), at - from));
        }
        let word = &s[lo..hi];
        match word {
            b"{" | b"(" | b"[" => stack.push(word == b"{" && prev != b"!" && before != b"!"),
            b"}" | b")" | b"]" => { stack.pop()?; }
            _ => {}
        }
        before = prev;
        prev = word;
    }
    None
}

/// The previous preparation ran to completion with no thread-local
/// reports or external reads. Reuse only an identical input or a digit
/// change within the crate's own lines, in the same compiler and with
/// the same dependency boundary, spans and column shifts.
pub(crate) fn reusable(
    rec: &PrepRecord, key: u64, src: &str, spans: Option<&MacroSpans>, scope_lines: Option<usize>, prediction: &Predicted,
) -> bool {
    let Some(lines) = rec.pure_lines else { return false };
    if lines != scope_lines.unwrap_or(usize::MAX) || rec.key != key || rec.spans_in.as_ref() != spans
        || rec.input.len() != src.len()
        || rec.text.len() != prediction.text.len() || rec.fix != prediction.fix || rec.spans_out != prediction.spans
    {
        return false;
    }
    if rec.input == src {
        return rec.text == prediction.text && rec.scope == prediction.scope;
    }
    // A compact module may have a separate source for resolving
    // scopes. Only accept a verbatim copy with the original offsets.
    match (&rec.scope, &prediction.scope) {
        (None, None) => {}
        (Some(old), Some(new)) if old.offsets == new.offsets && old.source == rec.input && new.source == src => {}
        _ => return false,
    }
    let (a, b) = (rec.input.as_bytes(), src.as_bytes());
    let p = common_prefix(a, b);
    let q = a.len() - common_suffix(a, b);
    if !b[p..q].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let Some(input) = decimal_statement(&rec.input, p, q) else { return false };
    if input.1 >= lines {
        return false;
    }
    let (x, y) = (rec.text.as_bytes(), prediction.text.as_bytes());
    let i = common_prefix(x, y);
    let j = x.len() - common_suffix(x, y);
    i < j && x[i..j] == a[p..q] && y[i..j] == b[p..q]
        && decimal_statement(&rec.text, i, j) == Some(input)
}

/// After macro expansion, an equal-width change of the numeric suffix
/// of a field or method can commute with module flattening and hoisting.
/// Both the input and the result must change by the same substitution.
/// Do not infer this from equal lengths or positions alone: require the
/// old and new spellings to be isolated and preserve every occurrence.
pub(crate) fn reusable_member(
    rec: &PrepRecord, key: u64, src: &str, spans: Option<&MacroSpans>, scope_lines: Option<usize>,
    prediction: &Predicted, crates: &[String],
) -> bool {
    if rec.input.len() != src.len() {
        return rec.pure_lines == Some(scope_lines.unwrap_or(usize::MAX)) && rec.key == key
            && predict_method(rec, src, spans).is_some_and(|guess| guess == *prediction);
    }
    if rec.pure_lines != Some(scope_lines.unwrap_or(usize::MAX)) || rec.key != key
        || rec.input.len() != src.len() || rec.text.len() != prediction.text.len()
        || rec.spans_in.as_ref() != spans || rec.fix != prediction.fix || rec.spans_out != prediction.spans
    {
        return false;
    }
    let Some((old, new)) = renamed_word(&rec.input, src) else { return false };
    let stem = |s: &str| s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let n = stem(old);
    // A digit-only change cannot turn an ordinary member into a
    // keyword, an internal mangled name, or a different token kind.
    if n < 3 || n == old.len() || n != stem(new) || old[..n] != new[..n]
        || !old.as_bytes()[0].is_ascii_lowercase() || old.contains("__") || old.len() > 64
        || !old.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        || crates.iter().any(|c| c.contains(old) || c.contains(new))
    {
        return false;
    }
    let changed = |before: &str, after: &str| -> Option<[usize; 3]> {
        if before.len() != after.len() || memchr::memmem::find(before.as_bytes(), new.as_bytes()).is_some() {
            return None;
        }
        let mut from = 0;
        let mut counts = [0usize; 3];
        for (count, at) in memchr::memmem::find_iter(before.as_bytes(), old.as_bytes()).enumerate() {
            let end = at + old.len();
            if count == 64 || before.as_bytes()[from..at] != after.as_bytes()[from..at] || after.get(at..end)? != new {
                return None;
            }
            let left = before[..at].trim_end();
            let right = before[end..].trim_start();
            let method = (left.ends_with('.') || left.ends_with(" fn") || left.ends_with("\nfn") || left == "fn")
                && right.starts_with('(');
            let field = (left.ends_with(['{', ',']) || left.ends_with(" pub") || left.ends_with("\npub"))
                && right.starts_with(':') && !right.starts_with("::");
            // A derive can also write the member in a plain description
            // string, e.g. "Type { name1, first }".
            let description = left.ends_with(['{', ',']) && right.starts_with([',', '}'])
                && left.rsplit_once('"').is_some_and(|(_, l)| l.contains('{') && l.bytes().all(|b| b.is_ascii_alphanumeric() || b" _,{".contains(&b)))
                && right.split_once('"').is_some_and(|(r, _)| r.ends_with('}') && r.bytes().all(|b| b.is_ascii_alphanumeric() || b" _,}".contains(&b)));
            if method { counts[0] += 1; }
            else if field { counts[1] += 1; }
            else if description { counts[2] += 1; }
            else { return None; }
            from = end;
        }
        ((counts[0] != 0 || counts[1] != 0) && before.as_bytes()[from..] == after.as_bytes()[from..]).then_some(counts)
    };
    let Some(count) = changed(&rec.input, src) else { return false };
    if changed(&rec.text, &prediction.text) != Some(count) { return false; }
    match (&rec.scope, &prediction.scope) {
        (None, None) => true,
        (Some(old), Some(new)) => old.offsets == new.offsets && old.source == rec.input && new.source == src,
        _ => false,
    }
}

pub(crate) fn reusable_literals(
    rec: &PrepRecord, key: u64, src: &str, spans: Option<&MacroSpans>, scope_lines: Option<usize>, predicted: &Predicted,
) -> bool {
    rec.key == key && rec.pure_lines == scope_lines && mapped_literals(rec, src, spans).is_some_and(|r| r == *predicted)
}

// The expanded token stream can contain built-in formatting
// invocations. Allow plain words before the first format field,
// never the field itself or escapes. A decimal must be an ordinary
// expression, not a field index, suffix, identifier or attribute.
fn editable_literal(s: &[u8], tokens: &[(u8, usize, usize)], i: usize, value: &[u8]) -> bool {
    let (kind, lo, hi) = tokens[i];
    let word = |j: usize| tokens.get(j).map_or(&[][..], |&(_, a, b)| &s[a..b]);
    if i < 3 { return false; }
    // Only a body expression, outside macro inputs and attributes.
    let mut frames = Vec::new();
    for j in 0..i {
        match word(j) {
            b"{" | b"[" | b"(" => frames.push(j),
            b"}" | b"]" | b")" => { frames.pop(); }
            _ => {}
        }
    }
    if !frames.iter().any(|&j| word(j) == b"{")
        || frames.iter().any(|&j| j > 0 && (word(j - 1) == b"#" || word(j - 1) == b"!" && !(kind == 2 && j == i - 1)))
    {
        return false;
    }
    if kind == 1 && s[lo].is_ascii_digit() && value[0].is_ascii_digit() {
        return matches!(word(i - 1), b"(" | b"," | b"=" | b"return" | b"|")
            && matches!(word(i + 1), b")" | b"," | b";" | b"}")
            && (word(i - 1) != b"|" || word(i - 2) == b"|");
    }
    if kind != 2 || s[lo] != b'"' || s[hi - 1] != b'"' || word(i - 1) != b"(" || word(i - 2) != b"!"
        || !matches!(word(i - 3), b"format" | b"format_args" | b"print" | b"println" | b"eprint" | b"eprintln")
    {
        return false;
    }
    let text = &s[lo..hi];
    // std_renames_edits decides whether to inspect paths and
    // imports using substring probes, including inside literals.
    // The quotes bound the search. Even a false positive could
    // change which scopes it consults, so fall back on either side.
    let affects_renames = |s: &[u8]| {
        let has = |word: &str| memchr::memmem::find(s, word.as_bytes()).is_some();
        ["mod", "as", "use ", "std", "core", "alloc"].into_iter().any(has)
            || crate::lexer::STD_RENAMES.iter().any(|&(module, name, _)| has(module) || has(name))
    };
    if affects_renames(text) || affects_renames(value) { return false; }
    let last = hi - lo - common_suffix(text, value);
    last > 1 && text[1..last].iter().all(|b| b.is_ascii_alphabetic() || *b == b' ')
        && value[1..last].iter().all(|b| b.is_ascii_alphabetic() || *b == b' ') && text[0] == value[0]
}

/// Changed literals in the leading source of an optimized binary, before
/// and after preparation. Validate all intervening bytes too (including
/// comments, attributes and whitespace). Only one-byte unsuffixed digits
/// and leading text in a direct format call may vary. Keep both scans
/// bounded even on unrelated edits.
pub fn body_edits(old: &str, new: &str) -> Option<Vec<(usize, usize)>> {
    if old.len() != new.len() || old == new { return None; }
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let tokens = crate::lexer::tokenize(a);
    let mut edits = Vec::new();
    let mut start = 0;
    for (i, &(kind, lo, hi)) in tokens.iter().enumerate() {
        if a[lo..hi] == b[lo..hi] { continue; }
        if edits.len() == 8 || a[start..lo] != b[start..lo] || !editable_literal(a, &tokens, i, &b[lo..hi]) {
            return None;
        }
        match kind {
            1 if hi == lo + 1 => {}
            2 if &a[tokens[i - 3].1..tokens[i - 3].2] == b"format" => {
                let text = &old[lo..hi];
                let before = text.find('{')?;
                if a[lo + before..hi] != b[lo + before..hi] || text[before..].starts_with("{{") {
                    return None;
                }
            }
            _ => return None,
        }
        edits.push((lo, hi));
        start = hi;
    }
    (!edits.is_empty() && a[start..] == b[start..]).then_some(edits)
}

/// The leading text of a direct format! invocation in expanded code.
/// Its first field ends the editable range. No escapes or substitutions
/// in that range, and no changes to a field, delimiter or expression.
pub fn format_prefixes(src: &str) -> Vec<(u32, &str)> {
    let b = src.as_bytes();
    let toks = crate::lexer::tokenize(b);
    let mut found = Vec::new();
    for w in toks.windows(4) {
        let (kind, lo, hi) = w[3];
        if kind != 2 || b[lo] != b'"' || b[hi - 1] != b'"' || hi <= lo + 1
            || &b[w[0].1..w[0].2] != b"format" || &b[w[1].1..w[1].2] != b"!" || &b[w[2].1..w[2].2] != b"("
        {
            continue;
        }
        let literal = &src[lo + 1..hi - 1];
        if let Some((prefix, rest)) = literal.split_once('{')
            && !rest.starts_with('{') && (4..=56).contains(&prefix.len())
            && prefix.bytes().all(|c| c.is_ascii_alphabetic() || b" .,:_-".contains(&c))
        {
            found.push(((lo + 1) as u32, prefix));
        }
    }
    found
}

/// Resolve a changed byte to the same single, fixed-width literal
/// accepted by the incremental preparation pass.
pub fn format_edit<'a>(old: &'a str, new: &'a str) -> Option<(u32, &'a str, &'a str)> {
    if old.len() != new.len() || old == new { return None; }
    let i = common_prefix(old.as_bytes(), new.as_bytes());
    let (at, a) = format_prefixes(old).into_iter()
        .find(|&(at, text)| (at as usize..at as usize + text.len()).contains(&i))?;
    let start = at as usize;
    let end = start + a.len();
    let b = new.get(start..end)?;
    if old[end..] != new[end..] { return None; }
    let tokens = crate::lexer::tokenize(old.as_bytes());
    let k = tokens.partition_point(|&(_, _, hi)| hi <= i);
    let &(_, lo, hi) = tokens.get(k)?;
    editable_literal(old.as_bytes(), &tokens, k, &new.as_bytes()[lo..hi]).then_some((at, a, b))
}

/// Equal-width literals in already expanded code. A compact module
/// has a map from prepared positions back to the source before path
/// rewriting. Use it in both directions to require the exact same
/// literal, at a unique location, with the same syntactic role.
fn mapped_literals(rec: &PrepRecord, src: &str, spans: Option<&MacroSpans>) -> Option<Predicted> {
    let scope = rec.scope.as_deref()?;
    let lines = rec.pure_lines.filter(|&n| n != usize::MAX && n != 0)?;
    let (old, new) = (rec.input.as_bytes(), src.as_bytes());
    if old.len() != new.len() || rec.spans_in.as_ref() != spans {
        return None;
    }
    let end = line_offset(old, lines)?;
    if old[end..] != new[end..] || scope.source.as_bytes().get(..end)? != &old[..end] {
        return None;
    }
    let input = crate::lexer::tokenize(&old[..end]);
    let mut edits = Vec::new();
    let mut start = 0;
    for (i, &(_, lo, hi)) in input.iter().enumerate() {
        if old[lo..hi] == new[lo..hi] { continue; }
        // Bound the number of token-prefix walks on unrelated edits.
        if edits.len() >= 8 || old[start..lo] != new[start..lo] || !editable_literal(old, &input, i, &new[lo..hi]) { return None; }
        edits.push((lo, hi));
        start = hi;
    }
    if edits.is_empty() || old[start..end] != new[start..end] { return None; }

    let output = rec.text.as_bytes();
    let prepared = crate::lexer::tokenize(&output[..line_offset(output, lines)?]);
    let mut matched = Vec::new();
    for (i, &(kind, a, b)) in prepared.iter().enumerate() {
        if !(kind == 2 || kind == 1 && output[a].is_ascii_digit()) { continue; }
        let lo = scope.original_offset(a);
        if let Ok(j) = edits.binary_search_by_key(&lo, |e| e.0) {
            let hi = edits[j].1;
            if matched.len() != j || scope.original_offset(b - 1) != hi - 1
                || output[a..b] != old[lo..hi] || !editable_literal(output, &prepared, i, &new[lo..hi])
            {
                return None;
            }
            matched.push((a, b));
        }
    }
    if matched.len() != edits.len() { return None; }
    let mut text = rec.text.clone();
    let mut scope = Box::new(scope.clone());
    for ((lo, hi), (a, b)) in edits.into_iter().zip(matched) {
        let replacement = src.get(lo..hi)?;
        text.replace_range(a..b, replacement);
        scope.source.replace_range(lo..hi, replacement);
    }
    Some(Predicted { text, fix: rec.fix.clone(), spans: rec.spans_out.clone(), scope: Some(scope) })
}

/// The prediction for input `src` (and the spans it is given) from the last build's record, when the edit is one it can
/// take as written: the old lines it changes are as the record's text has them, no column shift, hoisted item or
/// macro context is on them, and the new lines are plain (plain_lines)
pub(crate) fn predict(rec: &PrepRecord, key: u64, src: &str, spans_in: Option<&MacroSpans>) -> Option<Predicted> {
    let made = Made { text: &rec.text, fix: &rec.fix, spans: rec.spans_out.as_ref(), scope: rec.scope.as_deref() };
    let r = predict_why(rec, made, key, src, spans_in, false).or_else(|why| {
        if key != rec.key || rec.pure_lines.is_none() { return Err(why); }
        predict_method(rec, src, spans_in).or_else(|| mapped_literals(rec, src, spans_in)).ok_or(why)
    });
    if std::env::var_os("ZUSTC_PREP_SPEC_LOG").is_some() {
        eprintln!("prep: prediction: {}", r.as_ref().map_or_else(|why| *why, |_| "made"));
    }
    r.ok()
}

/// The prediction of what the passes up to the modules' flattening make of src (the record's Mid), as predict's
pub(crate) fn predict_mid(rec: &PrepRecord, key: u64, src: &str, spans_in: Option<&MacroSpans>) -> Option<Predicted> {
    let mid = rec.mid.as_ref()?;
    let made = Made { text: &mid.text, fix: &mid.fix, spans: mid.spans.as_ref(), scope: None };
    let r = predict_why(rec, made, key, src, spans_in, true);
    if std::env::var_os("ZUSTC_PREP_SPEC_LOG").is_some() {
        eprintln!("prep: prediction of the flattened text: {}", r.as_ref().map_or_else(|why| *why, |_| "made"));
    }
    r.ok()
}

/// The prediction of what the passes before the modules' flattening make of src (the record's mid0), as predict's
pub(crate) fn predict_mid0(rec: &PrepRecord, key: u64, src: &str, spans_in: Option<&MacroSpans>) -> Option<Predicted> {
    let mid = rec.mid0.as_ref()?;
    let made = Made { text: &mid.text, fix: &mid.fix, spans: mid.spans.as_ref(), scope: None };
    let r = predict_why(rec, made, key, src, spans_in, true);
    if std::env::var_os("ZUSTC_PREP_SPEC_LOG").is_some() {
        eprintln!("prep: prediction of the flattening's input: {}", r.as_ref().map_or_else(|why| *why, |_| "made"));
    }
    r.ok()
}

/// The length of what raw starts with alike the raw source the record's input was renamed from (its renames undone)
fn prefix_unrenamed(input: &[u8], renames: &[(u32, u8)], raw: &[u8]) -> usize {
    let mut i = 0;
    for &(at, k) in renames {
        let at = at as usize;
        let name = crate::lexer::STD_RENAMES[usize::from(k)].1.as_bytes();
        let same = common_prefix(&input[i..at], raw.get(i..).unwrap_or_default());
        if i + same < at {
            return i + same;
        }
        let same = common_prefix(name, raw.get(at..).unwrap_or_default());
        if same < name.len() {
            return at + same;
        }
        i = at + name.len();
    }
    i + common_prefix(&input[i..], raw.get(i..).unwrap_or_default())
}

/// The length of what raw ends with alike the raw source the record's input was renamed from
fn suffix_unrenamed(input: &[u8], renames: &[(u32, u8)], raw: &[u8]) -> usize {
    let (m, n) = (input.len(), raw.len());
    let mut s = 0;
    for &(at, k) in renames.iter().rev() {
        let at = at as usize;
        let name = crate::lexer::STD_RENAMES[usize::from(k)].1.as_bytes();
        let end = at + name.len();
        let part = m - s - end;
        let same = common_suffix(&input[end..m - s], &raw[..n.saturating_sub(s)]);
        if same < part {
            return s + same;
        }
        s += part;
        let same = common_suffix(name, &raw[..n.saturating_sub(s)]);
        if same < name.len() {
            return s + same;
        }
        s += name.len();
    }
    s + common_suffix(&input[..m - s], &raw[..n.saturating_sub(s)])
}

/// std_renames' result of raw predicted from the record (its input, the renames it was made by): the input's text
/// before and after what the edit changed, the changed text as raw has it. With the renames of that text. None when
/// the record's renames are not known, a rename is in the changed text, or a name std_renames renames is written there
pub(crate) fn predict_renamed(rec: &PrepRecord, raw: &str) -> Option<(String, Vec<(u32, u8)>)> {
    let renames = rec.renames.as_deref()?;
    let (input, b) = (rec.input.as_bytes(), raw.as_bytes());
    let p = prefix_unrenamed(input, renames, b);
    let s = suffix_unrenamed(input, renames, b).min(input.len().min(b.len()) - p);
    let (m, n) = (input.len(), b.len());
    if renames.iter().any(|&(at, k)| {
        let (at, len) = (at as usize, crate::lexer::STD_RENAMES[usize::from(k)].2.len());
        at + len > p && at < m - s
    }) {
        return None;
    }
    let changed = &b[p..n - s];
    if crate::lexer::STD_RENAMES.iter().any(|r| memchr::memmem::find(changed, r.1.as_bytes()).is_some()) {
        return None;
    }
    let mut out = String::with_capacity(n);
    out.push_str(rec.input.get(..p)?);
    out.push_str(raw.get(p..n - s)?);
    out.push_str(rec.input.get(m - s..)?);
    let shift = n as i64 - m as i64;
    let moved = renames.iter().map(|&(at, k)| if (at as usize) < p { (at, k) } else { ((at as i64 + shift) as u32, k) }).collect();
    if std::env::var_os("ZUSTC_PREP_SPEC_LOG").is_some() {
        eprintln!("prep: the renames predicted ({} bytes changed)", n - s - p);
    }
    Some((out, moved))
}

/// What a preparation made of a record's input: all of it (PrepRecord's own), or its first passes' (Mid)
#[derive(Clone, Copy)]
struct Made<'a> {
    text: &'a str,
    fix: &'a [(u32, u32, i32)],
    spans: Option<&'a MacroSpans>,
    scope: Option<&'a ModuleScopeSource>,
}

fn predict_why(rec: &PrepRecord, made: Made, key: u64, src: &str, spans_in: Option<&MacroSpans>, before_hoist: bool) -> Result<Predicted, &'static str> {
    if rec.key != key || rec.spans_in.is_some() != spans_in.is_some() {
        return Err("r1");
    }
    // (the record's own input: what it made of it (the build of an error, after the build that took it out again
    // found nothing to build and prepared nothing))
    if rec.input == src && rec.spans_in.as_ref() == spans_in {
        let scope = made.scope.map(|s| Box::new(s.clone()));
        return Ok(Predicted { text: made.text.to_string(), fix: made.fix.to_vec(), spans: made.spans.cloned(), scope });
    }
    predict_lines(rec, made, src, spans_in, before_hoist).or_else(|why| {
        if why == "r2" {
            return Err(why);
        }
        if let Some(prediction) = predict_function(rec, made, src) {
            return Ok(prediction);
        }
        if let Some(prediction) = predict_rename(rec, made, src, spans_in) {
            return Ok(prediction);
        }
        let log = std::env::var_os("ZUSTC_PREP_SPEC_LOG").is_some();
        let r = predict_in_literal(rec, made, src, spans_in);
        if log {
            eprintln!("prep: {why}, in a literal: {}", r.as_ref().map_or_else(|why| *why, |_| "made"));
        }
        r.or_else(|_| {
            let r = predict_doc_attrs(rec, made, src, spans_in);
            if log {
                eprintln!("prep: {why}, doc attributes: {}", r.as_ref().map_or_else(|why| *why, |_| "made"));
            }
            r
        })
        .map_err(|_| why)
    })
}

fn renamed_word<'a>(input: &'a str, src: &'a str) -> Option<(&'a str, &'a str)> {
    let old = input.as_bytes();
    if old.len() != src.len() {
        return None;
    }
    let p = common_prefix(old, src.as_bytes());
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    if !word(*old.get(p)?) {
        return None;
    }
    let start = old[..p].iter().rposition(|&c| !word(c)).map_or(0, |i| i + 1);
    let end = p + old[p..].iter().take_while(|&&c| word(c)).count();
    let was = &input[start..end];
    let now = src.get(start..end)?;
    if was.len() < 3 || old[start].is_ascii_digit() || now.as_bytes()[0].is_ascii_digit()
        || !now.bytes().all(word)
    {
        return None;
    }
    Some((was, now))
}

/// A renamed free function can lose its module prefix during flattening:
/// "fn m__f" and "m__f()" become "fn g" and "m::g()". Try the new source
/// lines verbatim at all three stages. This is only a prediction. In
/// particular another use or a new collision can change other lines, so
/// the complete preparation must still validate it before publication.
fn predict_function(rec: &PrepRecord, made: Made, src: &str) -> Option<Predicted> {
    if rec.input.len() == src.len() || made.scope.is_some() || !spans_recordable(made.spans) {
        return None;
    }
    let mut edits = Vec::new();
    let (mut a, mut b, mut line) = (0, 0, 0);
    let (mut definition, mut call) = (false, false);
    let mut names = None;
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    loop {
        let n = common_prefix(&rec.input.as_bytes()[a..], &src.as_bytes()[b..]);
        if a + n == rec.input.len() && b + n == src.len() { break; }
        if edits.len() >= 32 { return None; }
        line += crate::newlines::count(&src.as_bytes()[b..b + n]);
        let back = src.as_bytes()[b..b + n].iter().rev().take_while(|&&c| word(c)).count();
        let (i, j) = (a + n - back, b + n - back);
        let name = |s: &str| s.bytes().take_while(|&c| word(c)).count();
        let was = &rec.input[i..i + name(rec.input.get(i..)?)];
        let now = &src[j..j + name(src.get(j..)?)];
        if was.is_empty() || now.is_empty() || was.len() == now.len()
            || *names.get_or_insert((was, now)) != (was, now)
            || !rec.input[i + was.len()..].starts_with('(')
        {
            return None;
        }
        if src[..j].ends_with("fn ") { definition = true; }
        else if src[..j].ends_with("::") { call = true; }
        else { return None; }
        let start = src[..j].rfind('\n').map_or(0, |p| p + 1);
        let tail = src[j + now.len()..].split('\n').next()?;
        let new_line = &src[start..j + now.len() + tail.len()];
        if new_line.len() > 1024 || !new_line.is_ascii() || rec.input[i + was.len()..].split('\n').next()? != tail {
            return None;
        }
        let at = line_offset(made.text.as_bytes(), line)?;
        let old_line = made.text[at..].split('\n').next()?;
        if old_line.len() > 1024 || !old_line.is_ascii() || !old_line.contains(was) { return None; }
        let p = common_prefix(old_line.as_bytes(), new_line.as_bytes());
        let q = common_suffix(&old_line.as_bytes()[p..], &new_line.as_bytes()[p..]);
        edits.push((line + 1, at + p, at + old_line.len() - q, &new_line[p..new_line.len() - q]));
        a = i + was.len() + tail.len();
        b = j + now.len() + tail.len();
    }
    if !definition || !call { return None; }
    let mut text = String::with_capacity(made.text.len() + src.len().saturating_sub(rec.input.len()));
    let mut from = 0;
    for &(_, start, end, part) in &edits {
        text.push_str(made.text.get(from..start)?);
        text.push_str(part);
        from = end;
    }
    text.push_str(&made.text[from..]);
    let mut spans = made.spans.cloned();
    if let Some(s) = &mut spans {
        for &(_, start, end, part) in edits.iter().rev() {
            s.replace(start, end - start, part.len(), [(0, s.at(start))]);
        }
    }
    let mut fix = made.fix.to_vec();
    fix.retain(|&(l, _, _)| !edits.iter().any(|e| e.0 == l as usize));
    Some(Predicted { text, spans, scope: None, fix })
}

/// Changing the length of an ordinary method's name moves every following
/// byte. Find only method definitions and dot calls. A field or a local
/// with the same spelling can remain unchanged. Never rewrite by substring.
fn method_sites(src: &str, name: &str) -> Option<Vec<(usize, bool)>> {
    let mut sites = Vec::new();
    for at in memchr::memmem::find_iter(src.as_bytes(), name.as_bytes()) {
        let (before, after) = (&src[..at], &src[at + name.len()..]);
        if !after.starts_with('(') { continue; }
        let def = before.ends_with(" fn ") || before.ends_with("\nfn ") || before == "fn ";
        if !def && !before.ends_with('.') { continue; }
        let left = before.rsplit_once('\n').map_or(before, |(_, l)| l);
        let right = after.split_once('\n').map_or(after, |(r, _)| r);
        if sites.len() >= 32 || left.len() + right.len() > 1024 || !left.is_ascii() || !right.is_ascii()
            || left.contains(['"', '\'', '#', '/', '!']) || right.contains(['"', '\'', '#', '/', '!'])
        {
            return None;
        }
        if def && !["(&self)", "(&mut self)", "(self)", "(&self,", "(&mut self,", "(self,"].iter().any(|prefix| after.starts_with(prefix)) {
            return None;
        }
        sites.push((at, def));
    }
    Some(sites)
}

fn method_spans(old: Option<&MacroSpans>, sites: &[(usize, bool)], was: usize, now: usize) -> Option<Option<MacroSpans>> {
    let Some(old) = old else { return Some(None) };
    if !spans_recordable(Some(old)) { return None; }
    let mut spans = old.clone();
    for &(at, _) in sites.iter().rev() {
        let origin = old.at(at);
        if (1..was).any(|i| old.at(at + i) != origin) { return None; }
        spans.replace(at, was, now, [(0, origin)]);
    }
    Some(Some(spans))
}

fn predict_method(rec: &PrepRecord, src: &str, spans: Option<&MacroSpans>) -> Option<Predicted> {
    if rec.input.len() == src.len() || !spans_recordable(spans) { return None; }
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let p = common_prefix(rec.input.as_bytes(), src.as_bytes());
    let start = src.as_bytes()[..p].iter().rposition(|&b| !word(b))? + 1;
    let name = |s: &str| s.bytes().take_while(|&b| word(b)).count();
    let was = rec.input.get(start..start + name(rec.input.get(start..)?))?;
    let now = src.get(start..start + name(src.get(start..)?))?;
    let (short, long) = if was.len() < now.len() { (was, now) } else { (now, was) };
    if short.len() < 3 || long.len() > 64 || !long.starts_with(short) || !long.as_bytes()[0].is_ascii_lowercase()
        || !long.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') || long.contains("__")
        || !long[short.len()..].starts_with(|c: char| c == '_' || c.is_ascii_digit())
        || crate::lexer::is_keyword(short.as_bytes()) || crate::lexer::is_keyword(long.as_bytes())
        || crate::lexer::STD_RENAMES.iter().any(|&(_, n, _)| n == short || n == long)
    {
        return None;
    }
    let input = method_sites(&rec.input, was)?;
    if input.first()?.0 != start || !input.iter().any(|&(_, def)| def)
        || !method_sites(&rec.input, now)?.is_empty() || !method_sites(&rec.text, now)?.is_empty()
    {
        return None;
    }
    let mut i = 0;
    let mut j = 0;
    for &(at, _) in &input {
        if src.get(j..)?.as_bytes().get(..at - i)? != &rec.input.as_bytes()[i..at] { return None; }
        j += at - i;
        if !src.get(j..)?.starts_with(now) { return None; }
        j += now.len();
        i = at + was.len();
    }
    if rec.input[i..] != src[j..] || method_spans(rec.spans_in.as_ref(), &input, was.len(), now.len())?.as_ref() != spans {
        return None;
    }
    let output = method_sites(&rec.text, was)?;
    if output.len() != input.len() { return None; }
    // The same occurrences, on their original lines, clear of any
    // column fix at or after the name, hoisted tail or rewritten token.
    let mut prev = (0, 0);
    let mut line = 1;
    for (&(a, def), &(b, is_def)) in input.iter().zip(&output) {
        let in_lines = crate::lexer::count_newlines(&rec.input.as_bytes()[prev.0..a]);
        let out_lines = crate::lexer::count_newlines(&rec.text.as_bytes()[prev.1..b]);
        if def != is_def || in_lines != out_lines { return None; }
        line += in_lines;
        let col = b - rec.text[..b].rfind('\n').map_or(0, |n| n + 1) + 1;
        if rec.fix.iter().any(|&(l, c, _)| l as usize == line && c as usize >= col) { return None; }
        prev = (a, b);
    }
    let scope = if let Some(old) = rec.scope.as_deref() {
        if old.source != rec.input { return None; }
        let mut offsets = old.offsets.clone();
        for (&(a, _), &(b, _)) in input.iter().zip(&output).rev() {
            if old.original_offset(b) != a || old.original_offset(b + was.len()) != a + was.len() { return None; }
            offsets = offsets.moved_past(a + was.len(), now.len() as isize - was.len() as isize);
        }
        Some(Box::new(ModuleScopeSource { source: src.to_string(), offsets }))
    } else { None };
    let mut text = String::with_capacity(rec.text.len() + src.len().saturating_sub(rec.input.len()));
    let mut prev = 0;
    for &(at, _) in &output {
        text.push_str(&rec.text[prev..at]);
        text.push_str(now);
        prev = at + was.len();
    }
    text.push_str(&rec.text[prev..]);
    let spans = method_spans(rec.spans_out.as_ref(), &output, was.len(), now.len())?;
    Some(Predicted { text, spans, scope, fix: rec.fix.clone() })
}


/// A renamed field can occur many times in a derive expansion, on
/// lines that preparation rewrote. Equal byte widths preserve offsets.
/// This is a prediction only: the complete text, spans, column shifts
/// and module scopes still have to agree with the full preparation.
fn predict_rename(rec: &PrepRecord, made: Made, src: &str, spans: Option<&MacroSpans>) -> Option<Predicted> {
    if rec.spans_in.as_ref() != spans { return None; }
    let (was, now) = renamed_word(&rec.input, src)?;
    let old = rec.input.as_bytes();
    // Every occurrence must change in the same way. Check this before
    // allocating any of the predicted outputs.
    let mut prev = 0;
    for i in memchr::memmem::find_iter(old, was.as_bytes()) {
        if old[prev..i] != src.as_bytes()[prev..i] || src.get(i..i + was.len())? != now {
            return None;
        }
        prev = i + was.len();
    }
    if old[prev..] != src.as_bytes()[prev..] {
        return None;
    }
    let scope = made.scope.map(|sc| Box::new(ModuleScopeSource {
        source: sc.source.replace(was, now),
        offsets: sc.offsets.clone(),
    }));
    Some(Predicted {
        text: made.text.replace(was, now),
        fix: made.fix.to_vec(),
        spans: made.spans.cloned(),
        scope,
    })
}

/// Where the string literal that `line`'s end is in opens (its quote), when it is in one: the strings, chars and
/// lifetimes of one line read as a lexer reads them; None in a comment or past a raw string
fn literal_open(line: &[u8]) -> Option<usize> {
    let mut open = None;
    let mut i = 0;
    while i < line.len() {
        let c = line[i];
        if open.is_some() {
            match c {
                b'\\' => i += 2,
                b'"' => {
                    open = None;
                    i += 1;
                }
                _ => i += 1,
            }
            continue;
        }
        match c {
            b'"' => {
                open = Some(i);
                i += 1;
            }
            b'/' if matches!(line.get(i + 1), Some(b'/' | b'*')) => return None,
            b'r' if matches!(line.get(i + 1), Some(b'"')) || (line.get(i + 1) == Some(&b'#') && matches!(line.get(i + 2), Some(b'"' | b'#'))) => {
                return None;
            }
            b'\'' => {
                // (a char: an escape and what is up to its closing quote, or one char and its closing quote; else a
                // lifetime or a label)
                if line.get(i + 1) == Some(&b'\\') {
                    i += 3 + memchr::memchr(b'\'', line.get(i + 3..)?)? + 1;
                } else {
                    let k = match line.get(i + 1) {
                        Some(&b) if b < 0x80 => 1,
                        Some(&b) if b >= 0xf0 => 4,
                        Some(&b) if b >= 0xe0 => 3,
                        Some(_) => 2,
                        None => 1,
                    };
                    i += if line.get(i + 1 + k) == Some(&b'\'') { k + 2 } else { 1 };
                }
            }
            _ => i += 1,
        }
    }
    open
}

/// The prediction for an edit in one string literal (a doc attribute's text, a message) that keeps its length: the
/// literal as it was, written once in the input and once in what was made of it, is there as it is now (no line,
/// column shift or span moved). For the edits of the long lines a derive's expansion is
fn predict_in_literal(rec: &PrepRecord, made: Made, src: &str, spans_in: Option<&MacroSpans>) -> Result<Predicted, &'static str> {
    let (old, new) = (rec.input.as_bytes(), src.as_bytes());
    if old.len() != new.len() {
        return Err("l1");
    }
    let p = common_prefix(old, new);
    let end = old.len() - common_suffix(&old[p..], &new[p..]);
    let bad = |b: &[u8]| b.iter().any(|&c| matches!(c, b'"' | b'\\' | b'\n' | b'\r' | b'{' | b'}'));
    if end == p || end - p > 4096 || bad(&old[p..end]) || bad(&new[p..end]) {
        return Err("l2");
    }
    let line = old[..p].iter().rposition(|&c| c == b'\n').map_or(0, |at| at + 1);
    let open = line + literal_open(&old[line..p]).ok_or("l3")?;
    let mut close = end;
    loop {
        match old.get(close) {
            Some(b'\\') => close += 2,
            Some(b'"') => break,
            Some(b'\n') | None => return Err("l4"),
            Some(_) => close += 1,
        }
    }
    let (was, now) = (&rec.input[open..=close], &src[open..=close]);
    let once = |text: &str| -> Result<Option<usize>, &'static str> {
        let mut at = memchr::memmem::find_iter(text.as_bytes(), was.as_bytes());
        let first = at.next();
        if at.next().is_some() { Err("l5") } else { Ok(first) }
    };
    once(&rec.input)?;
    if rec.spans_in.as_ref() != spans_in {
        return Err("l6");
    }
    // (not found in what was made: a macro's expansion read it (`println!`'s, `concat!`'s), not predicted)
    let swap = |text: &str| -> Result<String, &'static str> {
        let at = once(text)?.ok_or("l7")?;
        let mut out = text.to_string();
        out.replace_range(at..at + was.len(), now);
        Ok(out)
    };
    let text = swap(made.text)?;
    let scope = match made.scope {
        None => None,
        Some(sc) => Some(Box::new(ModuleScopeSource { source: swap(&sc.source)?, offsets: sc.offsets.clone() })),
    };
    Ok(Predicted { text, fix: made.fix.to_vec(), spans: made.spans.cloned(), scope })
}

/// Expanded macros can contain the source line as a u32 literal. After a
/// whole-line insertion or deletion, recognize a suffix that differs only
/// in such literals. Equal widths keep span offsets and column fixes intact.
/// Only predict stages before hoisting. The literal can also change the
/// generated names of nested items. Each stage is verified in start_split.
fn shifted_literals<'a>(old: &'a str, new: &'a str) -> Option<(usize, usize, Vec<(&'a str, &'a str)>)> {
    let skip_old = old.len().saturating_sub(new.len());
    let skip_new = new.len().saturating_sub(old.len());
    let removed = old.get(..skip_old)?;
    let added = new.get(..skip_new)?;
    if !(removed.ends_with('\n') || added.ends_with('\n')) || !plain_lines(removed) || !plain_lines(added) {
        return None;
    }
    let delta = added.lines().count() as i64 - removed.lines().count() as i64;
    let (a, b) = (&old[skip_old..], &new[skip_new..]);
    let mut edits = vec![];
    let mut at = 0;
    while at < a.len() {
        at += common_prefix(&a.as_bytes()[at..], &b.as_bytes()[at..]);
        if at == a.len() {
            break;
        }
        if !a.as_bytes()[at].is_ascii_digit() {
            return None;
        }
        let start = a.as_bytes()[..at].iter().rposition(|c| !c.is_ascii_digit()).map_or(0, |i| i + 1);
        let end = at + a.as_bytes()[at..].iter().position(|c| !c.is_ascii_digit())?;
        let was = a[start..end].parse::<u32>().ok()?;
        let now = b.get(start..end)?.parse::<u32>().ok()?;
        if now as i64 - was as i64 != delta || !a[end..].starts_with("u32") || !b[end..].starts_with("u32") {
            return None;
        }
        at = end + 3;
        edits.push((&a[start..at], &b[start..at]));
    }
    Some((skip_old, skip_new, edits))
}

/// The prediction for an edit of whole lines that are plain (plain_lines), as the record's text has them
fn predict_lines(rec: &PrepRecord, made: Made, src: &str, spans_in: Option<&MacroSpans>, before_hoist: bool) -> Result<Predicted, &'static str> {
    let (old, new) = (rec.input.as_bytes(), src.as_bytes());
    // (the changed lines: old[from..old_end] are new[from..new_end], whole lines, with a line after them in both)
    let same_prefix = common_prefix(old, new);
    let from = old[..same_prefix].iter().rposition(|&c| c == b'\n').map_or(0, |at| at + 1);
    let room = old.len().min(new.len()) - from;
    let same_suffix = common_suffix(&old[from..], &new[from..]).min(room);
    let mut old_end = old.len() - same_suffix;
    let mut new_end = new.len() - same_suffix;
    while old_end < old.len() && !(old_end > 0 && old[old_end - 1] == b'\n' && new[new_end - 1] == b'\n') {
        old_end += 1;
        new_end += 1;
    }
    if old_end >= old.len() || (old_end == from && new_end == from) {
        return Err("r2");
    }
    let (old_text, new_text) = (&rec.input[from..old_end], &src[from..new_end]);
    let mut literals = vec![];
    if old_text.len() + new_text.len() > 1 << 16 {
        return Err("r3");
    }
    if !plain_lines(old_text) || !plain_lines(new_text) {
        if !before_hoist {
            if std::env::var_os("ZUSTC_PREP_SPEC_LOG").is_some() {
                eprintln!("prep: r3 old {} bytes {:?}\nnew {} bytes {:?}", old_text.len(), &old_text[..old_text.floor_char_boundary(300)], new_text.len(), &new_text[..new_text.floor_char_boundary(300)]);
            }
            return Err("r3");
        }
        let (take_old, take_new, edits) = shifted_literals(old_text, new_text).ok_or("r3")?;
        old_end = from + take_old;
        new_end = from + take_new;
        literals = edits;
    }
    let (old_text, new_text) = (&rec.input[from..old_end], &src[from..new_end]);
    let first = crate::lexer::count_newlines(&old[..from]);
    let old_lines = crate::lexer::count_newlines(old_text.as_bytes());
    let new_lines = crate::lexer::count_newlines(new_text.as_bytes());
    let past = first + old_lines;
    let delta = new_lines as i64 - old_lines as i64;
    // (the body of the record's text has the input's lines; the hoisted items follow it, each after its mark)
    let out = made.text.as_bytes();
    let out_from = line_offset(out, first).ok_or("q11")?;
    let out_past = line_offset(out, past).ok_or("q12")?;
    if &made.text[out_from..out_past] != old_text {
        return Err("r4");
    }
    let input_lines = crate::lexer::count_newlines(old) + 1;
    let body_end = line_offset(out, input_lines).map_or(out.len(), |at| at - 1);
    if body_end < out_past {
        return Err("r5");
    }
    // (each mark moved as the line it names, when that is past the edit; none on the edited lines, nor one whose
    // item's lines reach them)
    let (new_tail, resized) = moved_marks(&made.text[body_end..], |start, lines| {
        if start >= past {
            Ok(delta)
        } else if start + lines < first {
            Ok(0)
        } else {
            Err("r7")
        }
    })?;
    if resized {
        digits_moved(made.fix, made.spans, input_lines)?;
    }
    // (the column shifts: none on the edited lines, those past them moved)
    let mut fix = Vec::with_capacity(made.fix.len());
    for &(l, c, d) in made.fix {
        let line = (l as usize).checked_sub(1).ok_or("q16")?;
        if line < first {
            fix.push((l, c, d));
        } else if line >= past {
            fix.push(((l as i64 + delta) as u32, c, d));
        } else {
            return Err("r8");
        }
    }
    // (the spans: the edit's text takes the origin of the text it replaces, as in the spans given, which must be
    // the record's so edited)
    let spans = match (&rec.spans_in, spans_in, made.spans) {
        (Some(was), Some(given), Some(out_spans)) => {
            if !spans_recordable(Some(given)) {
                return Err("r9");
            }
            // (the edit's text with the origin the given spans give it, the changes elsewhere as they are)
            let origin = given.at(from);
            let mut expect = was.clone();
            expect.replace(from, old_end - from, new_text.len(), [(0, origin)]);
            if &expect != given {
                if std::env::var_os("ZUSTC_PREP_SPEC_LOG").is_some() {
                    let (a, b) = (expect.to_text(), given.to_text());
                    let d = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
                    eprintln!("prep: r10 edit {from}..{old_end} -> {} expect {:?}\ngiven {:?}", new_text.len(), &a[d.saturating_sub(80)..(d + 120).min(a.len())], &b[d.saturating_sub(80)..(d + 120).min(b.len())]);
                }
                return Err("r10");
            }
            let mut s = out_spans.clone();
            s.replace(out_from, out_past - out_from, new_text.len(), [(0, origin)]);
            Some(s)
        }
        (None, None, None) => None,
        _ => return Err("r11"),
    };
    // (the module scopes' source: the input itself, as written, when nothing was expanded in it; its offsets past
    // the edit moved by what it adds, in each round's text)
    // (the source the scope offsets start from is the input after thread_local! is expanded: the edit is in it as in
    // the input, with what is before it or what is after it as the input has it)
    let scope = match made.scope {
        None => None,
        Some(scope) => {
            let grow = new_text.len() as isize - old_text.len() as isize;
            let was = &scope.source;
            let (source, at) = if was.len() >= old.len() - from && was.as_bytes().ends_with(&old[from..]) {
                let at = was.len() - (old.len() - from);
                (format!("{}{}", &was[..at], &src[from..]), at + old_text.len())
            } else if was.as_bytes().starts_with(&old[..old_end]) {
                (format!("{}{}", &src[..new_end], &was[old_end..]), old_end)
            } else {
                return Err("r12");
            };
            Some(Box::new(ModuleScopeSource { source, offsets: scope.offsets.moved_past(at, grow) }))
        }
    };
    let mut text = String::with_capacity(made.text.len() + new_text.len());
    text.push_str(&made.text[..out_from]);
    text.push_str(new_text);
    text.push_str(&made.text[out_past..body_end]);
    text.push_str(&new_tail);
    // Flattening may have rewritten paths between the literals. If one
    // disappeared or another occurrence matches, verification falls back.
    let mut at = out_from + new_text.len();
    for (was, now) in literals {
        at += text[at..].find(was).ok_or("r13")?;
        text.replace_range(at..at + was.len(), now);
        at += was.len();
    }
    Ok(Predicted { text, fix, spans, scope })
}

/// The hoisted items' part of a made text (after its body) with each mark's line moved by what `mv` gives for it
/// (from the line its item starts on, 0-based, and the lines past that one its item reaches), or why the prediction
/// is not made; and whether a mark got another number of digits (the offsets past it moved: see digits_moved)
fn moved_marks(tail: &str, mv: impl Fn(usize, usize) -> Result<i64, &'static str>) -> Result<(String, bool), &'static str> {
    let mut resized = false;
    let starts: Vec<usize> = crate::prep::hoist_mark_starts(tail).collect();
    let mut new_tail = String::with_capacity(tail.len());
    let mut at = 0;
    for (k, &s) in starts.iter().enumerate() {
        let num_at = s + HOIST_MARK.len();
        let num_end = num_at + tail[num_at..].find("*/").ok_or("q13")?;
        let n: usize = tail[num_at..num_end].parse().ok().ok_or("q14")?;
        let start = n.checked_sub(1).ok_or("q15")?;
        let end = starts.get(k + 1).copied().unwrap_or(tail.len());
        // (the piece's lines: its first, and the newlines in it but the one before the next mark or the last one)
        let lines = crate::lexer::count_newlines(tail[s..end].as_bytes()).saturating_sub(1);
        let m = (n as i64 + mv(start, lines)?) as usize;
        resized |= digits(m) != digits(n);
        new_tail.push_str(&tail[at..num_at]);
        new_tail.push_str(&m.to_string());
        at = num_end;
    }
    new_tail.push_str(&tail[at..]);
    Ok((new_tail, resized))
}

/// Whether a prediction whose marks got other numbers of digits (moved_marks) can be made: the bytes past such a
/// mark moved, which only spans and the hoisted items' column shifts read (none of them; body_lines: the made
/// text's body's lines)
fn digits_moved(fix: &[(u32, u32, i32)], spans: Option<&MacroSpans>, body_lines: usize) -> Result<(), &'static str> {
    if spans.is_some() || fix.iter().any(|&(l, _, _)| l as usize > body_lines) { Err("r6") } else { Ok(()) }
}

const DOC_OPEN: &[u8] = b"# [doc = \"";

/// Built-in derives left intact by macro expansion are processed after
/// preparation. Match only the plain, single-name form printed by expansion.
fn builtin_derive_len(text: &[u8]) -> usize {
    const OPEN: &[u8] = b"# [derive (";
    const CLOSE: &[u8] = b" ) ] ";
    let Some(rest) = text.strip_prefix(OPEN) else { return 0 };
    let Some(n) = memchr::memchr(b' ', rest) else { return 0 };
    if rest[n..].starts_with(CLOSE) && matches!(&rest[..n],
        b"Clone" | b"Copy" | b"Debug" | b"Default" | b"Eq" | b"Hash" | b"Ord" | b"PartialEq" | b"PartialOrd")
    {
        OPEN.len() + n + CLOSE.len()
    } else {
        0
    }
}

/// A built-in derive followed by documentation, either part optional.
fn outer_attrs_len(text: &[u8], at: usize) -> usize {
    let mut i = at + builtin_derive_len(&text[at..]);
    while text[i..].starts_with(DOC_OPEN) {
        let lit = i + DOC_OPEN.len();
        let Some(close) = text[lit..].iter().position(|&c| matches!(c, b'"' | b'\\' | b'\n' | b'\r')) else { break };
        let end = lit + close;
        if text[end] != b'"' || !text[end + 1..].starts_with(b" ] ") {
            break;
        }
        i = end + 4;
    }
    i - at
}

/// The start of this derive must be at an item boundary in a module.
/// In particular, a macro argument or string containing the printed text of
/// a declaration is not a declaration. Check the outer attributes as well:
/// an insertion inside some other attribute is not a new outer attribute.
fn derive_item(input: &[u8], first: usize, at: usize) -> bool {
    let Some(head) = input.get(first..at) else { return false };
    if !head.starts_with(b"# [derive (") || !head.ends_with(b"] ")
        || !crate::lexer::starts_token(input, first) || !crate::lexer::starts_token(input, at)
    {
        return false;
    }
    let mut stack = Vec::new();
    let mut prev = &b""[..];
    let mut before = prev;
    let mut depth = None;
    for (_, lo, hi) in crate::lexer::tokenize_text(&input[..at]) {
        let w = &input[lo..hi];
        if lo == first {
            if !matches!(prev, b"" | b";" | b"{" | b"}" | b"]") || stack.iter().any(|&(_, module)| !module) {
                return false;
            }
            depth = Some(stack.len());
        }
        if let Some(n) = depth {
            if stack.len() < n || stack.len() == n && !matches!((prev, w), (_, b"#") | (b"#", b"[")) {
                return false;
            }
            if matches!(w, b"!" | b"{" | b"}") { return false; }
        }
        match w {
            b"(" => stack.push((b')', false)),
            b"[" => stack.push((b']', false)),
            b"{" => stack.push((b'}', before == b"mod" && prev != b"!")),
            b")" | b"]" | b"}" if stack.pop().is_none_or(|(close, _)| close != w[0]) => return false,
            _ => {}
        }
        before = prev;
        prev = w;
    }
    prev == b"]" && depth == Some(stack.len())
}

/// In an expanded crate, outer documentation and built-in derives on a
/// procedural macro's output are inert during preparation. Reuse only when
/// the declaration and all generated code are identical and the only
/// other change is the matching padding at the end of that expansion.
pub(crate) fn reusable_docs(
    rec: &PrepRecord, key: u64, src: &str, spans: Option<&MacroSpans>, scope_lines: Option<usize>, predicted: &Predicted,
) -> bool {
    let Some(lines) = rec.pure_lines else { return false };
    if key != rec.key || rec.input.len() >= src.len() { return false; }
    let (a, b) = (rec.input.as_bytes(), src.as_bytes());
    let q = common_prefix(a, b);
    let size = outer_attrs_len(b, q);
    if size == 0 { return false; }
    let first = memchr::memrchr(b'\n', &a[..q]).map_or(0, |at| at + 1);
    let rest = a[q..].strip_prefix(b"pub ").unwrap_or(&a[q..]);
    if !rest.starts_with(b"struct ") && !rest.starts_with(b"enum ") || !derive_item(a, first, q) {
        return false;
    }
    let Some(end) = memchr::memchr(b'\n', &a[q..]) else { return false };
    if memchr::memmem::find(&a[q..q + end], b"} /*zust:pm*/").is_none() { return false; }
    // Keep this to prose that cannot introduce path syntax, comment
    // delimiters, module declarations or expansion markers in a text scan.
    let derive = builtin_derive_len(&b[q..]);
    let mut at = q + derive;
    let mut count = usize::from(derive != 0);
    while at < q + size {
        let start = at + DOC_OPEN.len();
        let Some(n) = memchr::memchr(b'"', &b[start..q + size]) else { return false };
        let prose = &b[start..start + n];
        if !prose.iter().all(|c| c.is_ascii_alphanumeric() || b" _.-,()/?:".contains(c))
            || prose.windows(2).any(|s| s == b"::" || s == b"//")
            || prose.split(|c| !c.is_ascii_alphanumeric() && *c != b'_').any(|s| matches!(s, b"mod" | b"use" | b"as" | b"pub"))
        {
            return false;
        }
        count += 1;
        at = start + n + 4;
    }
    if a.len().checked_add(count + size) != Some(b.len())
        || crate::newlines::count(&a[..first]) >= lines
        || lines.saturating_add(count) != scope_lines.unwrap_or(usize::MAX)
    {
        return false;
    }
    let start = q + end + 1;
    let next = start + size;
    if a[q..start] != b[q + size..next] || !b[next..next + count].iter().all(|&c| c == b'\n')
        || a[start..] != b[next + count..] {
        return false;
    }
    // Check all macro origins, hoisted lines, column shifts and module
    // offsets, including when another predictor also matched the edit.
    let made = Made { text: &rec.text, fix: &rec.fix, spans: rec.spans_out.as_ref(), scope: rec.scope.as_deref() };
    predict_doc_attrs(rec, made, src, spans).is_ok_and(|doc| doc == *predicted)
}

/// In an expanded workspace the added line is passed on unchanged to
/// parsing, type checking and code generation. Restrict the new tokens to
/// a discarded decimal literal or a call through an unshadowed std path.
/// No binding, item, macro, constructor or user type can be introduced.
pub fn isolated_statement(src: &str, start: usize, end: usize, own: usize, crates: &[String]) -> Option<()> {
    let line = src.get(start..end)?.strip_suffix('\n')?;
    if line.len() > 512 || line.contains(['\n', '\r']) || !plain_lines(line) {
        return None;
    }
    let expr = line.trim().strip_prefix("let _")?.trim_start().strip_prefix('=')?
        .trim().strip_suffix(';')?.trim_end();
    let mut root = None;
    let decimal = if let Some((path, args)) = expr.split_once('(') {
        let mut words = path.trim_end().split("::");
        let krate = words.next()?;
        if !matches!(krate, "std" | "core") || crates.iter().any(|k| k == krate) {
            return None;
        }
        let name = |x: &str| x.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            && !crate::lexer::is_keyword(x.as_bytes()) && !x.contains("__")
            && x.bytes().all(|b| b.is_ascii_lowercase() || b == b'_' || b.is_ascii_digit());
        let (module, function) = (words.next()?, words.next()?);
        if !name(module) || !name(function) || words.next().is_some()
            || crate::lexer::STD_RENAMES.iter().any(|&(_, name, _)| module == name || function == name)
        {
            return None;
        }
        // A new final segment cannot refer to an item renamed by
        // flattening, hoisting, or constructor disambiguation.
        let b = src.as_bytes();
        let matches = memchr::memmem::Finder::new(function.as_bytes());
        if matches.find(&b[..start]).is_some() || matches.find(&b[end..]).is_some() {
            return None;
        }
        root = Some(krate.as_bytes());
        args.strip_suffix(')')?.trim()
    } else {
        expr
    };
    let digits = decimal.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || !matches!(&decimal[digits..], "" | "i8" | "u8" | "i16" | "u16" | "i32" | "u32" | "i64" | "u64" | "i128" | "u128" | "isize" | "usize") {
        return None;
    }

    // Prove this is the first statement of an actual file-level fn.
    // Check the whole enclosing crate for aliases and glob imports,
    // including imports that occur later in the same block.
    let bytes = src.as_bytes();
    let b = bytes.get(..line_offset(bytes, own)?)?;
    let tokens = crate::lexer::tokenize_text(b);
    let word = |i: usize| tokens.get(i).map_or(&[][..], |&(_, a, z)| &b[a..z]);
    let at = start + line.len() - line.trim_start().len();
    let k = tokens.partition_point(|&(_, p, _)| p < at);
    if k < 5 || tokens.get(k)? != &(0, at, at + 3) || word(k - 1) != b"{" || word(k - 2) != b")"
        || word(k - 3) != b"(" || tokens[k - 4].0 != 0 || word(k - 5) != b"fn" {
        return None;
    }
    let mut stack = Vec::new();
    let mut importing = false;
    for (i, &(kind, _, _)) in tokens.iter().enumerate() {
        if i == k - 5 && !stack.is_empty() {
            return None;
        }
        let token = word(i);
        if token == b"use" {
            importing = stack.is_empty() || stack.as_slice() == [k - 1];
        }
        if token == b";" { importing = false; }
        if let Some(root) = root {
            if importing && token == b"*" { return None; }
            if kind == 0 && token.strip_prefix(b"r#").unwrap_or(token) == root
                && (word(i + 1) != b":" || word(i + 2) != b":" || importing && i > 0 && word(i - 1) != b"use")
            {
                return None;
            }
        }
        match token {
            b"{" | b"(" | b"[" => stack.push(i),
            b"}" | b")" | b"]" => { stack.pop()?; }
            _ => {}
        }
    }
    stack.is_empty().then_some(())
}

pub(crate) fn reusable_statement(
    rec: &PrepRecord, key: u64, src: &str, spans: Option<&MacroSpans>, scope_lines: Option<usize>,
    predicted: &Predicted, crates: &[String], own: usize,
) -> bool {
    let previous = match scope_lines {
        Some(n) if n == own && n > 1 => n - 1,
        None => usize::MAX,
        _ => return false,
    };
    if own < 2 || key != rec.key || rec.pure_lines != Some(previous)
        || rec.input.len() >= src.len() || src.len() - rec.input.len() > 513 { return false; }
    let (a, b) = (rec.input.as_bytes(), src.as_bytes());
    let p = common_prefix(a, b);
    let Some(start) = memchr::memrchr(b'\n', &b[..p]).map(|i| i + 1) else { return false };
    let end = start + (b.len() - a.len());
    if a[start..] != b[end..] || crate::newlines::count(&a[..start]) >= own - 1
        || isolated_statement(src, start, end, own, crates).is_none() { return false; }
    let made = Made { text: &rec.text, fix: &rec.fix, spans: rec.spans_out.as_ref(), scope: rec.scope.as_deref() };
    predict_lines(rec, made, src, spans, false).is_ok_and(|r| r == *predicted)
}

/// A plain field read replaced by a decimal in a call argument cannot
/// introduce a name, binding, item, macro or new scope. Require the old
/// line to have survived preparation verbatim, outside any hoisted item.
/// The normal analysis still type-checks and compiles the changed body.
pub(crate) fn reusable_argument(
    rec: &PrepRecord, key: u64, src: &str, spans: Option<&MacroSpans>, scope_lines: Option<usize>,
    predicted: &Predicted, own: usize,
) -> bool {
    if own == 0 || scope_lines.is_some_and(|n| n != own) || rec.key != key
        || rec.pure_lines != Some(scope_lines.unwrap_or(usize::MAX)) || rec.scope.is_some()
        || rec.input.len().abs_diff(src.len()) > 256
    {
        return false;
    }
    let (a, b) = (rec.input.as_bytes(), src.as_bytes());
    let p = common_prefix(a, b);
    if p == a.len().min(b.len()) { return false; }
    let line = |s: &[u8], at: usize| {
        let end = at + memchr::memchr(b'\n', &s[at..])?;
        let start = memchr::memrchr(b'\n', &s[..at]).map_or(0, |i| i + 1);
        (end - start <= 512).then_some((start, end))
    };
    let (Some((mut start, mut stop)), Some((mut from, mut to))) = (line(a, p), line(b, p)) else { return false };
    // A previous message-only rebuild can have patched the object without
    // touching the preparation record. Accept only a change of plain text
    // inside one standalone print invocation, then inspect the next edit.
    let mut message = None;
    if a[stop..] != b[to..] {
        let (old, new) = (&rec.input[start..stop], &src[from..to]);
        let Some((prefix, _)) = old.split_once('"') else { return false };
        if !matches!(prefix.trim_start(), "print!(" | "println!(" | "eprint!(" | "eprintln!(")
            || !new.starts_with(prefix) || p <= start + prefix.len()
        {
            return false;
        }
        let plain = |s: &str| s.strip_prefix(prefix).and_then(|s| s.strip_prefix('"'))
            .and_then(|s| s.strip_suffix("\");")).is_some_and(|s| {
                let mut bytes = s.bytes();
                while let Some(c) = bytes.next() {
                    match c {
                        b'\\' if matches!(bytes.next(), Some(b'n' | b't' | b'r')) => {}
                        b'"' | b'\\' | b'{' | b'}' => return false,
                        _ if !c.is_ascii() => return false,
                        _ => {}
                    }
                }
                true
            });
        if !plain(old) || !plain(new) { return false; }
        message = Some(start + old.len() - old.trim_start().len());
        let next = common_prefix(&a[stop..], &b[to..]);
        if next == (a.len() - stop).min(b.len() - to) { return false; }
        let (Some(older), Some(newer)) = (line(a, stop + next), line(b, to + next)) else { return false };
        (start, stop) = older;
        (from, to) = newer;
    }
    let (old, new) = (&rec.input[start..stop], &src[from..to]);
    let Some(number) = new.trim().strip_suffix(',') else { return false };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !number.split_once('.').map_or_else(|| digits(number), |(x, y)| digits(x) && digits(y)) { return false; }
    let Some((base, field)) = old.trim().strip_suffix(',').and_then(|s| s.split_once('.')) else { return false };
    let name = |s: &str| s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && !crate::lexer::is_keyword(s.as_bytes()) && !s.contains("__")
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if !name(base) || !name(field) || a[stop..] != b[to..] { return false; }

    // Inspect the tokens, not just the line. A lookalike in a string,
    // comment, pattern, attribute or macro input is not a call argument.
    let Some(end) = line_offset(a, own) else { return false };
    if stop >= end { return false; }
    let tokens = crate::lexer::tokenize_text(&a[..end]);
    if let Some(at) = message && !tokens.iter().any(|&(kind, lo, _)| kind == 0 && lo == at) { return false; }
    let word = |k: usize| tokens.get(k).map_or(&[][..], |&(_, x, y)| &a[x..y]);
    let at = start + old.len() - old.trim_start().len();
    let k = tokens.partition_point(|&(_, x, _)| x < at);
    if k < 2 || tokens.get(k) != Some(&(0, at, at + base.len())) || !matches!(word(k - 1), b"(" | b",")
        || word(k + 1) != b"." || word(k + 2) != field.as_bytes() || word(k + 3) != b"," { return false; }
    let mut stack = vec![];
    for t in 0..k {
        match word(t) {
            b"(" | b"[" | b"{" => stack.push(t),
            b")" | b"]" | b"}" => { if stack.pop().is_none() { return false; } }
            _ => {}
        }
    }
    let Some(call) = stack.pop() else { return false };
    let Some(&body) = stack.first() else { return false };
    let mut header = (0..body).rev().take_while(|&t| !matches!(word(t), b";" | b"{" | b"}"));
    if call == 0 || word(call) != b"(" || tokens[call - 1].0 != 0 || crate::lexer::is_keyword(word(call - 1))
        || stack.iter().any(|&t| word(t) != b"{"
            || t > 0 && word(t - 1) == b"!" || t > 1 && word(t - 2) == b"!")
        || !header.any(|t| word(t) == b"fn")
        || !(body..call).any(|t| word(t) == b"let" && word(t + 1) == base.as_bytes() && word(t + 2) == b"=")
    {
        return false;
    }
    let made = Made { text: &rec.text, fix: &rec.fix, spans: rec.spans_out.as_ref(), scope: None };
    predict_lines(rec, made, src, spans, false).is_ok_and(|r| r == *predicted)
}

pub(crate) fn verify_docs(
    src: &str, crates: &[String], cfg: Option<&crate::cfg::CfgSet>, mut spans: Option<MacroSpans>, scope_lines: Option<usize>, prediction: &Predicted,
) {
    let mut fix = vec![];
    let (p, clear) = recorded(|| crate::prep::prep_full_staged(src, crates, &mut fix, cfg, spans.as_mut(), scope_lines, true, None));
    let real = real_of(p, fix, spans);
    assert!(clear && same_as(&real, prediction), "internal: reused preparation differs from full preparation");
}

fn chars(b: &[u8]) -> usize {
    b.iter().filter(|&&c| (c & 0xC0) != 0x80).count()
}

/// Predict outer attribute edits on an item a derive's expansion writes (the
/// long line of the item and its derives' output, then the blank lines its source had, a doc comment's line being
/// one of them): the doc attributes at one place of the line are others, and the blank lines after it more or fewer.
/// The record's text has the line as the input had it up to that place (no rename before it): the attributes are
/// put there in it, and the blank lines in its lines; the marks, column shifts and spans past them moved
fn predict_doc_attrs(rec: &PrepRecord, made: Made, src: &str, spans_in: Option<&MacroSpans>) -> Result<Predicted, &'static str> {
    let (old, new) = (rec.input.as_bytes(), src.as_bytes());
    let p = common_prefix(old, new);
    if p == old.len().min(new.len()) {
        return Err("d1");
    }
    let ls = old[..p].iter().rposition(|&c| c == b'\n').map_or(0, |at| at + 1);
    // (where the attributes that differ begin: the last that opens on p's line before p or at it, in either text,
    // when it reaches p; else p)
    let covering = |t: &[u8]| {
        let hi = (p + DOC_OPEN.len()).min(t.len());
        memchr::memmem::rfind(&t[ls..hi], DOC_OPEN).map(|i| ls + i).filter(|&s| s + outer_attrs_len(t, s) >= p)
    };
    let q = if builtin_derive_len(&new[p..]) > 0 { p } else { covering(old).max(covering(new)).unwrap_or(p) };
    let (a, b) = (outer_attrs_len(old, q), outer_attrs_len(new, q));
    if (a == 0 && b == 0) || old[q..q + a] == new[q..q + b] {
        return Err("d2");
    }
    // (the rest alike but for newlines added at the start of a line or taken there)
    let (ro, rn) = (&old[q + a..], &new[q + b..]);
    let k = rn.len() as i64 - ro.len() as i64;
    let p2 = common_prefix(ro, rn);
    let n = k.unsigned_abs() as usize;
    let (longer, shorter) = if k > 0 { (rn, ro) } else { (ro, rn) };
    if k == 0 {
        if p2 != ro.len() {
            return Err("d3");
        }
    } else if p2 == 0 || shorter[p2 - 1] != b'\n' || !longer[p2..p2 + n].iter().all(|&c| c == b'\n') || longer[p2 + n..] != shorter[p2..] {
        return Err("d3");
    }
    let first = crate::lexer::count_newlines(&old[..q]);
    let r_old = q + a + p2;
    let lr = first + crate::lexer::count_newlines(&old[q..r_old]);
    // (the made line as the input's up to q, the attributes there, and the word after them)
    let out = made.text.as_bytes();
    let out_ls = line_offset(out, first).ok_or("d4")?;
    let out_q = out_ls + (q - ls);
    let word = {
        let w = &old[q + a..];
        &w[..w.iter().take(16).position(|&c| c == b' ' || c == b'\n').unwrap_or(w.len().min(16))]
    };
    if out.get(out_ls..out_q) != Some(&old[ls..q]) || out.get(out_q..out_q + a) != Some(&old[q..q + a]) || !out[out_q + a..].starts_with(word) {
        return Err("d4");
    }
    let input_lines = crate::lexer::count_newlines(old) + 1;
    let body_end = line_offset(out, input_lines).map_or(out.len(), |at| at - 1);
    let out_r = if k == 0 { out_q + a } else { line_offset(out, lr).ok_or("d5")? };
    if out_r < out_q + a || out_r > body_end || (k < 0 && !out.get(out_r..out_r + n).is_some_and(|x| x.iter().all(|&c| c == b'\n'))) {
        return Err("d5");
    }
    // (the lines past the newlines' place moved by them; no item hoisted from the lines taken, nor one whose lines
    // reach the doc attributes' line from before it or reach the newlines' place)
    let (new_tail, resized) = moved_marks(&made.text[body_end..], |start, lines| {
        if start >= lr {
            if k < 0 && start < lr + n { Err("d6") } else { Ok(k) }
        } else if (start < first && start + lines >= first) || start + lines >= lr {
            Err("d6")
        } else {
            Ok(0)
        }
    })?;
    if resized {
        digits_moved(made.fix, made.spans, input_lines)?;
    }
    let qcol = chars(&old[ls..q]) as u32;
    let (ca, cb) = (chars(&old[q..q + a]) as u32, chars(&new[q..q + b]) as u32);
    let mut fix = Vec::with_capacity(made.fix.len());
    for &(l, c, d) in made.fix {
        let line = (l as usize).checked_sub(1).ok_or("q16")?;
        if line == first {
            if c <= qcol {
                fix.push((l, c, d));
            } else if c <= qcol + ca {
                return Err("d7");
            } else {
                fix.push((l, c - ca + cb, d));
            }
        } else if line < lr {
            fix.push((l, c, d));
        } else if k < 0 && line < lr + n {
            return Err("d7");
        } else {
            fix.push(((l as i64 + k) as u32, c, d));
        }
    }
    // (the given spans, the record's with the same changes, and the made text's with them)
    let r_new = r_old - a + b;
    let out_r_new = out_r - a + b;
    let spans = match (&rec.spans_in, spans_in, made.spans) {
        (Some(was), Some(given), Some(out_spans)) => {
            if !spans_recordable(Some(given)) {
                return Err("d8");
            }
            let (at_q, at_r) = (given.at(q), given.at(r_new));
            let edit = |s: &mut MacroSpans, q: usize, r: usize| {
                s.replace(q, a, b, [(0, at_q)]);
                if k > 0 {
                    s.replace(r, 0, n, [(0, at_r)]);
                } else if k < 0 {
                    s.replace(r, n, 0, [(0, at_r)]);
                }
            };
            let mut expect = was.clone();
            edit(&mut expect, q, r_new);
            if &expect != given {
                return Err("d8");
            }
            let mut s = out_spans.clone();
            edit(&mut s, out_q, out_r_new);
            Some(s)
        }
        (None, None, None) => None,
        _ => return Err("d8"),
    };
    // (the module scopes' source, as predict_lines has it, the edit being the text from q to past the newlines;
    // its offsets moved past the attributes, then past the newlines)
    let scope = match made.scope {
        None => None,
        Some(scope) => {
            let (old_end, new_end) = (r_old + if k < 0 { n } else { 0 }, r_new + if k > 0 { n } else { 0 });
            let was = &scope.source;
            // (base: q's place in it)
            let (source, base) = if was.len() >= old.len() - q && was.as_bytes().ends_with(&old[q..]) {
                let base = was.len() - (old.len() - q);
                (format!("{}{}", &was[..base], &src[q..]), base)
            } else if was.as_bytes().starts_with(&old[..old_end]) {
                (format!("{}{}", &src[..new_end], &was[old_end..]), q)
            } else {
                return Err("d9");
            };
            let mut offsets = scope.offsets.moved_past(base + a, b as isize - a as isize);
            if k != 0 {
                offsets = offsets.moved_past(base + (r_old - q - a) + b + if k < 0 { n } else { 0 }, k as isize);
            }
            Some(Box::new(ModuleScopeSource { source, offsets }))
        }
    };
    let mut text = String::with_capacity(made.text.len() + b + n);
    text.push_str(&made.text[..out_q]);
    text.push_str(&src[q..q + b]);
    text.push_str(&made.text[out_q + a..out_r]);
    if k > 0 {
        text.extend(std::iter::repeat_n('\n', n));
        text.push_str(&made.text[out_r..body_end]);
    } else {
        text.push_str(&made.text[out_r + n..body_end]);
    }
    text.push_str(&new_tail);
    Ok(Predicted { text, fix, spans, scope })
}

/// Whether the preparation on this thread left the macros' and cfg's thread-local reports as they start (it read
/// nothing the session reads after it there)
fn reports_clear() -> bool {
    use crate::macros::{BAD_DEF, BAD_FOLLOW, BAD_FRAGMENT, DUP_EXPORT, EXPORTED, UNBOUND};
    BAD_FRAGMENT.with(|c| c.borrow().is_none())
        && BAD_FOLLOW.with(|c| c.borrow().is_none())
        && !BAD_DEF.with(|c| c.get())
        && UNBOUND.with(|c| c.borrow().is_none())
        && DUP_EXPORT.with(|c| c.borrow().is_none())
        && EXPORTED.with(|c| c.borrow().is_empty())
}

/// f's result on this thread, and whether it read nothing the session reads after it there: the macros' and cfg's
/// reports as they start (reports_clear), no OUT_DIR, no variable of the process's environment
pub(crate) fn recorded<T>(f: impl FnOnce() -> T) -> (T, bool) {
    let ((v, out_dir_read), env_reads) = crate::cfg::recording_env_reads(|| crate::cfg::recording_out_dir_read(true, f));
    (v, reports_clear() && !out_dir_read && env_reads.is_empty())
}

/// A full preparation's result as the session takes it: its text marked, the column shifts it added, its spans
/// after it (spans: those it was made with, now after it) and its sources
fn real_of(p: R<crate::prep::Prep>, fix: Vec<(u32, u32, i32)>, mut spans: Option<MacroSpans>) -> Real {
    p.map(|mut p| {
        let lint = p.expanded_lint_source.take();
        let scope = p.module_scope_source.take();
        let text = crate::prep::marked_with_spans(p, spans.as_mut());
        (text, fix, spans, lint, scope)
    })
}

/// Whether a full preparation's result is the prediction
fn same_as(real: &Real, predicted: &Predicted) -> bool {
    match real {
        Ok((text, fix, spans, None, scope)) => {
            *text == predicted.text && *fix == predicted.fix && *spans == predicted.spans && *scope == predicted.scope
        }
        _ => false,
    }
}

/// The record to keep of a full preparation of src (mids: its text before the modules' flattening and after it),
/// when it read nothing the session reads after it (clear)
fn record_of(key: u64, src: String, spans_in: Option<MacroSpans>, real: &Real, mids: Mids, clear: bool, renames: Option<Vec<(u32, u8)>>) -> Option<PrepRecord> {
    match real {
        Ok((text, fix, spans, None, scope)) if clear && spans_recordable(spans.as_ref()) => Some(PrepRecord {
            key, pure_lines: None, input: src, spans_in, text: text.clone(), fix: fix.clone(), spans_out: spans.clone(), scope: scope.clone(),
            mid: mids.flattened.filter(|m| spans_recordable(m.spans.as_ref())), renames,
            mid0: mids.before.filter(|m| spans_recordable(m.spans.as_ref())),
        }),
        _ => None,
    }
}

/// The verdict on a prediction, given the full preparation's result (same: it is the prediction)
#[allow(clippy::too_many_arguments)]
fn verdict(same: bool, clear: bool, key: u64, src: String, spans_in: Option<MacroSpans>, real: Real, mids: Mids, renames: Option<Vec<(u32, u8)>>) -> Verdict {
    // (ZUSTC_PREP_SPEC_MISS: every prediction taken as missed, for the tests of the analysis done again; `full` also
    // without the real result, which is then prepared again where the analysis runs)
    let forced = std::env::var("ZUSTC_PREP_SPEC_MISS").ok();
    let same = same && forced.is_none();
    let clear = clear && forced.as_deref() != Some("full");
    let record = record_of(key, src, spans_in, &real, mids, clear, renames);
    Verdict { same, real: (!same && clear).then_some(real), record, record_write: None }
}

/// Starts the full preparation of src on a thread, to compare with `predicted`
#[allow(clippy::too_many_arguments)]
pub(crate) fn start(
    predicted: Arc<Predicted>, key: u64, src: String, crates: Vec<String>, cfg: Option<crate::cfg::CfgSet>, spans_in: Option<MacroSpans>,
    scope_lines: Option<usize>, expanded: bool, renames: Renames, write_to: Option<std::path::PathBuf>,
) -> Speculation {
    let status = Arc::new(AtomicU8::new(0));
    let flag = status.clone();
    let (given, stage0) = start_stage0(renames);
    // (src's tokens, if this thread read them (prep::std_renames): the thread's first pass reads them, not again)
    let toks = crate::lexer::kept_tokens(src.as_bytes());
    let body = move || {
        behind();
        let t0 = std::env::var_os("ZUSTC_PREP_PROF").map(|_| std::time::Instant::now());
        if let Some(toks) = toks {
            crate::lexer::keep_tokens_of(src.as_bytes(), toks);
        }
        let mut spans = spans_in.clone();
        let (mut fix, mut mids) = (vec![], Mids::default());
        let (p, clear) = recorded(|| {
            crate::prep::prep_full_staged(&src, &crates, &mut fix, cfg.as_ref(), spans.as_mut(), scope_lines, expanded, Some(&mut mids))
        });
        let t1 = t0.map(|t| (t, t.elapsed()));
        let real = real_of(p, fix, spans);
        let same = clear && same_as(&real, &predicted);
        if let Some((t, prep)) = t1 {
            eprintln!("prep: the full preparation {:.1} ms, compared {:.1} ms", prep.as_secs_f64() * 1e3, (t.elapsed() - prep).as_secs_f64() * 1e3);
        }
        let v = match renames_of(stage0, given, &src) {
            Ok(renames) => verdict(same, clear, key, src, spans_in, real, mids, renames),
            Err((src, renames)) => verdict_of_renamed(key, src, renames, &crates, cfg.as_ref(), spans_in, scope_lines, expanded),
        };
        flag.store(if v.same { 1 } else { 2 }, Ordering::Release);
        v
    };
    let handle = std::thread::spawn(move || written_early(body(), write_to, scope_lines));
    Speculation { handle, status }
}

/// A prediction of the final result allows analysis to start immediately.
/// With just the flattened text we can still run the stages in parallel,
/// waiting for the verified result before starting analysis.
pub(crate) enum SplitPrediction {
    Final(Arc<Predicted>),
    Flattened(Predicted),
}

/// start in two stages beside each other: on this thread the passes to the modules' flattening (prep::
/// prep_to_flattened), compared with mid, their predicted result; on another the later passes on mid's text, compared
/// with `predicted`. The full preparation is the later passes on the first ones' result (prep::prep_full_staged): both
/// stages the same, it is the prediction. Else the first stage's result goes on to the end here, unless it is mid's,
/// which the second stage went on from. With mid0, the prediction of the flattening's input, the first stage is two
/// beside each other too: the passes before the flattening here (prep::prep_to_flatten), compared with mid0, and the
/// flattening of mid0's text on a thread of its own (prep::flatten_core). mid and mid0 are predicted from the record
/// (predict_mid, predict_mid0) on the threads that go on from them (none: the first stage goes on here)
#[allow(clippy::too_many_arguments)]
pub(crate) fn start_split(
    prediction: SplitPrediction, rec: Arc<PrepRecord>, key: u64, src: String, crates: Vec<String>, cfg: Option<crate::cfg::CfgSet>,
    spans_in: Option<MacroSpans>, scope_lines: Option<usize>, expanded: bool, renames: Renames, write_to: Option<std::path::PathBuf>,
) -> Speculation {
    let (predicted, flattened) = match prediction {
        SplitPrediction::Final(p) => (Some(p), None),
        SplitPrediction::Flattened(p) => (None, Some(p)),
    };
    let status = Arc::new(AtomicU8::new(0));
    let (given, stage0) = start_stage0(renames);
    let prof = std::env::var_os("ZUSTC_PREP_PROF").is_some();
    let (src, spans_in) = (Arc::new(src), Arc::new(spans_in));
    // (mid and mid0 as their threads predict them, sent here when they are made)
    let (mid_tx, mid_rx) = std::sync::mpsc::channel::<Option<Arc<Predicted>>>();
    let (mid0_tx, mid0_rx) = std::sync::mpsc::channel::<Option<Arc<Predicted>>>();
    // (the second stage: its text marked, the column shifts it added, its spans after it, whether it read nothing the
    // session reads after it, and whether its result is the prediction's, given mid's)
    let second = {
        let (rec, src, spans_in, predicted, crates) = (rec.clone(), src.clone(), spans_in.clone(), predicted.clone(), crates.clone());
        std::thread::spawn(move || {
            behind();
            let t0 = prof.then(std::time::Instant::now);
            let mid = flattened.or_else(|| predict_mid(&rec, key, &src, (*spans_in).as_ref())).map(Arc::new);
            drop((rec, src, spans_in));
            let _ = mid_tx.send(mid.clone());
            let mid = mid?;
            let mut spans = mid.spans.clone();
            let mut fix = vec![];
            let mut lap = crate::prep::PassLaps::new("prep_full's second stage");
            let ((text, moved), clear) = recorded(|| crate::prep::prep_after_flattening(&mid.text, &crates, &mut fix, spans.as_mut(), &mut lap));
            drop(lap);
            let p = crate::prep::Prep { text, moved, expanded_lint_source: None, module_scope_source: None };
            let text = crate::prep::marked_with_spans(p, spans.as_mut());
            let n = mid.fix.len();
            let same = clear && predicted.as_ref().is_some_and(|predicted| predicted.scope.is_none() && text == predicted.text && spans == predicted.spans
                && predicted.fix.len() == n + fix.len() && predicted.fix[..n] == mid.fix[..] && predicted.fix[n..] == fix[..]);
            if let Some(t0) = t0 {
                eprintln!("prep: the second stage {:.1} ms", t0.elapsed().as_secs_f64() * 1e3);
            }
            Some((text, fix, spans, clear, same))
        })
    };
    // (the flattening of mid0's text: what it made (its text, all the column shifts, its spans after it), and whether
    // it read nothing the session reads after it. ZUSTC_NO_PREP_SPLIT0: none, the flattening is done after the passes
    // before it)
    let flattening = if std::env::var_os("ZUSTC_NO_PREP_SPLIT0").is_none() {
        let (rec, src, spans_in, crates) = (rec.clone(), src.clone(), spans_in.clone(), crates.clone());
        Some(std::thread::spawn(move || {
            behind();
            let t0 = prof.then(std::time::Instant::now);
            let m0 = predict_mid0(&rec, key, &src, (*spans_in).as_ref()).map(Arc::new);
            drop((rec, src, spans_in));
            let _ = mid0_tx.send(m0.clone());
            let m0 = m0?;
            let mut spans = m0.spans.clone();
            let mut fix = m0.fix.clone();
            let mut lap = crate::prep::PassLaps::new("prep_full's flattening stage");
            let (flat, clear) = recorded(|| crate::prep::flatten_core(&m0.text, &crates, &mut fix, spans.as_mut(), &mut lap));
            drop(lap);
            let text = flat.unwrap_or_else(|| m0.text.clone());
            if let Some(t0) = t0 {
                eprintln!("prep: the flattening stage {:.1} ms", t0.elapsed().as_secs_f64() * 1e3);
            }
            Some((Mid { text, fix, spans }, clear))
        }))
    } else {
        drop(mid0_tx);
        None
    };
    drop(rec);
    let flag = status.clone();
    let toks = crate::lexer::kept_tokens(src.as_bytes());
    let body = move || {
        behind();
        let t0 = prof.then(std::time::Instant::now);
        if let Some(toks) = toks {
            crate::lexer::keep_tokens_of(src.as_bytes(), toks);
        }
        let mut spans = (*spans_in).clone();
        let mut fix = vec![];
        let mut lap = crate::prep::PassLaps::new("prep_full's first stage");
        // (the passes before the flattening, then it: on the thread of its own when they made mid0, else here, and
        // that thread's result is not waited for)
        let (a, clear_a) = recorded(|| {
            crate::prep::prep_to_flatten(&src, &crates, &mut fix, cfg.as_ref(), spans.as_mut(), scope_lines, expanded, &mut lap)
        });
        let mut made0 = None;
        let (a, clear_a) = match a {
            Ok(a) => {
                // (ZUSTC_PREP_SPLIT0_MISS: the passes before the flattening taken as not predicted, for the tests of
                // the flattening here)
                let mid0 = mid0_rx.recv().ok().flatten();
                let same0 = mid0.as_ref().is_some_and(|mid0| {
                    clear_a && a.only_text() && a.text(&src) == mid0.text && fix == mid0.fix && spans == mid0.spans
                }) && std::env::var_os("ZUSTC_PREP_SPLIT0_MISS").is_none();
                if let (Some(t0), Some(_)) = (t0, &mid0) {
                    eprintln!("prep: the passes before the flattening {:.1} ms, {}", t0.elapsed().as_secs_f64() * 1e3, if same0 { "predicted" } else { "not predicted" });
                }
                made0 = a.mid(&src, &fix, spans.as_ref());
                match flattening.filter(|_| same0).and_then(|h| h.join().ok().flatten()) {
                    Some((m, clear_b)) => {
                        fix = m.fix;
                        spans = m.spans;
                        (Ok(crate::prep::Flattened::of_text(m.text)), clear_a && clear_b)
                    }
                    None => {
                        let (a, clear_b) = recorded(|| a.flatten(&src, &crates, &mut fix, spans.as_mut(), &mut lap));
                        (Ok(a), clear_a && clear_b)
                    }
                }
            }
            Err(e) => (Err(e), clear_a),
        };
        let owned = |src: Arc<String>, spans_in: Arc<Option<MacroSpans>>| {
            (Arc::try_unwrap(src).unwrap_or_else(|a| (*a).clone()), Arc::try_unwrap(spans_in).unwrap_or_else(|a| (*a).clone()))
        };
        let a = match a {
            Ok(a) => a,
            Err(e) => {
                let _ = second.join();
                let (src, spans_in) = owned(src, spans_in);
                let v = match renames_of(stage0, given, &src) {
                    Ok(renames) => verdict(false, clear_a, key, src, spans_in, Err(e), Mids::default(), renames),
                    Err((src, renames)) => verdict_of_renamed(key, src, renames, &crates, cfg.as_ref(), spans_in, scope_lines, expanded),
                };
                flag.store(2, Ordering::Release);
                return v;
            }
        };
        // (ZUSTC_PREP_SPLIT_FIRST_MISS: the first stage taken as not predicted, for the tests of its going on here)
        let mid = mid_rx.recv().ok().flatten();
        let first_same = mid.as_ref().is_some_and(|mid| {
            clear_a && a.only_text() && a.text(&src) == mid.text && fix == mid.fix && spans == mid.spans
        }) && std::env::var_os("ZUSTC_PREP_SPLIT_FIRST_MISS").is_none();
        drop(mid);
        if let Some(t0) = t0 {
            eprintln!("prep: the first stage {:.1} ms, {}", t0.elapsed().as_secs_f64() * 1e3, if first_same { "predicted" } else { "not predicted" });
        }
        let made = a.mid(&src, &fix, spans.as_ref());
        let second = second.join().ok().flatten();
        let (real, clear, same) = match second {
            Some((text, b_fix, b_spans, clear_b, same_b)) if first_same => {
                drop(lap);
                fix.extend(b_fix);
                (Ok((text, fix, b_spans, None, None)), clear_b, same_b)
            }
            _ => {
                let (p, clear_f) = recorded(|| a.finish(&src, &crates, &mut fix, spans.as_mut(), &mut lap));
                drop(lap);
                let real = real_of(Ok(p), fix, spans);
                let clear = clear_a && clear_f;
                let same = clear && predicted.as_ref().is_some_and(|p| same_as(&real, p));
                (real, clear, same)
            }
        };
        let (src, spans_in) = owned(src, spans_in);
        let renames = match renames_of(stage0, given, &src) {
            Ok(renames) => renames,
            Err((src, renames)) => {
                let v = verdict_of_renamed(key, src, renames, &crates, cfg.as_ref(), spans_in, scope_lines, expanded);
                flag.store(2, Ordering::Release);
                return v;
            }
        };
        // (ZUSTC_PREP_SPLIT_VERIFY: the stages' result checked against the full preparation's, on this thread, and
        // what the record keeps of the passes before the flattening and after it)
        if std::env::var_os("ZUSTC_PREP_SPLIT_VERIFY").is_some() && clear {
            let mut spans = spans_in.clone();
            let mut fix = vec![];
            let mut mids = Mids::default();
            let full = crate::prep::prep_full_staged(&src, &crates, &mut fix, cfg.as_ref(), spans.as_mut(), scope_lines, expanded, Some(&mut mids));
            let full = real_of(full, fix, spans);
            let ok = match (&real, &full) {
                (Ok(x), Ok(y)) => x.0 == y.0 && x.1 == y.1 && x.2 == y.2 && x.3 == y.3 && x.4 == y.4,
                (Err(_), Err(_)) => true,
                _ => false,
            };
            assert!(ok, "prep: the split preparation is not the full one (first stage {first_same})");
            assert!(mids.before == made0 && mids.flattened == made, "prep: the split preparation's mids are not the full one's");
        }
        if let Some(t0) = t0 {
            eprintln!("prep: the split preparation {:.1} ms, {}", t0.elapsed().as_secs_f64() * 1e3, if same { "the prediction" } else { "missed" });
        }
        if predicted.is_none() && std::env::var_os("ZUSTC_PREP_SPEC_LOG").is_some() {
            eprintln!("prep: flattened prediction verified: {first_same}");
        }
        let v = verdict(same, clear, key, src, spans_in, real, Mids { before: made0, flattened: made }, renames);
        flag.store(if v.same { 1 } else { 2 }, Ordering::Release);
        v
    };
    let handle = std::thread::spawn(move || written_early(body(), write_to, scope_lines));
    Speculation { handle, status }
}

impl Speculation {
    pub(crate) fn missed(&self) -> bool {
        self.status.load(Ordering::Acquire) == 2
    }

    /// Whether the full preparation is the prediction; else the real result, when it can be used, and the record to
    /// keep either way
    pub(crate) fn finish(self) -> (bool, Option<Real>, Option<PrepRecord>, Option<std::thread::JoinHandle<()>>) {
        match self.handle.join() {
            Ok(v) => (v.same, v.real, v.record, v.record_write),
            Err(_) => (false, None, None, None),
        }
    }
}

/// The key a record is kept under: what else the preparation reads than the source
pub(crate) fn key(compiler: u128, crates: &[String], cfg: Option<&crate::cfg::CfgSet>, expanded: bool, scope_lines: bool, spans: bool) -> u64 {
    let mut h = crate::key::KeyHasher::new();
    h.add(&compiler);
    h.add(&crates);
    h.add(&cfg.map(|c| format!("{c:?}")));
    h.add(&(expanded, scope_lines, spans));
    h.finish() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declaration_snapshot_only_allows_fixed_width_body_literals() {
        let digit = "fn f(){ let f = || 1; }";
        assert!(body_edits(digit, &digit.replace('1', "8")).is_some());
        let label = r#"fn f(){ format!("Count: {count}"); }"#;
        assert!(body_edits(label, &label.replace("Count", "Value")).is_some());
        assert!(body_edits(label, &label.replace("count", "other")).is_none());
        for src in [
            "const N: u8 = 1;",
            "fn f(){ let _ = 11; }",
            "fn f(){ let _ = 1u8; }",
            "fn f(){ let _ = [0; 1]; }",
            "fn f(){ let _ = tuple.1; }",
            "fn f(){ assert_eq!(v, 1); }",
            "fn f(){ /* n = 1; */ }",
            "fn f(){ #[test(n = 1)] fn g() {} }",
            r#"fn f(){ let _ = "1"; }"#,
        ] {
            assert!(body_edits(src, &src.replace('1', "2")).is_none(), "{src}");
        }
        assert!(body_edits(digit, &digit.replace('1', "10")).is_none());
        assert!(body_edits(digit, &digit.replace("|| 1", "|  8")).is_none());
    }

    #[test]
    fn doc_on_expanded_item_preserves_columns_and_hoists() {
        let prepare = |src: &str, lines: usize| {
            let mut memo = crate::prep::PrepMemo::default();
            memo.expanded = true;
            memo.spec_keep = true;
            memo.rmeta_from = lines;
            memo.spec_compiler = 9;
            let mut fix = vec![];
            let mut spans = MacroSpans::new(2021);
            crate::prep::prep_with_spans(src, &["dep".to_string()], &mut fix, None, &mut memo, Some(&mut spans)).unwrap();
            memo.spec_new.unwrap()
        };
        let src = "mod inner {\n# [derive (Debug ) ] # [repr (C ) ] pub struct Item {pub x : u32 , } /*zust:pm*/ impl Item { fn get(&self) -> u32 { self.x } }\n\nfn extra() { fn later() {} later(); }\n}\npub mod dep {\n    pub fn foo() {}\n}\n";
        let rec = prepare(src, 5);
        let spans = rec.spans_in.as_ref();
        assert!(spans.is_some());
        let change = |docs: &str, pad: &str| src.replace("pub struct", &format!("{docs}pub struct")).replace("\n\nfn extra", &format!("\n{pad}\nfn extra"));
        for (docs, pad, n) in [
            ("# [doc = \" A type.\" ] ", "\n", 6),
            ("# [derive (Eq ) ] ", "\n", 6),
            ("# [derive (Hash ) ] # [doc = \" More\" ] ", "\n\n", 7),
            ("# [doc = \" First\" ] # [doc = \" Second\" ] ", "\n\n", 7),
        ] {
            let changed = change(docs, pad);
            let other = prepare(&changed, n);
            let prediction = predict(&rec, rec.key, &changed, spans).unwrap();
            let reuse = |key, lines, spans| reusable_docs(&rec, key, &changed, spans, Some(lines), &prediction);
            assert!(reuse(rec.key, n, spans));
            assert_eq!(prediction.text, other.text);
            assert_eq!(prediction.fix, other.fix);
            assert!(prediction.scope == other.scope);
            assert!(prediction.spans == other.spans_out);
            assert!(!reuse(rec.key ^ 1, n, spans));
            assert!(!reuse(rec.key, n - 1, spans));
            assert!(!reuse(rec.key, n, None));
        }
        for changed in [
            change("# [doc = \" unsafe::path\" ] ", "\n"),
            change("# [derive (Custom ) ] ", "\n"),
            change("# [derive (other :: Hash ) ] ", "\n"),
            change("# [derive (Hash , Debug ) ] ", "\n"),
            change("# [derive (Debug ) ] ", ""),
            change("# [derive (Hash ) ] ", "\n").replace("self.x", "self.y"),
            change("# [doc = \" mod hidden\" ] ", "\n"),
            change("# [doc = \" prose\" ] ", ""),
            change("# [doc = \" prose\" ] ", "\n").replace("self.x", "self.y"),
            change("# [doc = \" prose\" ] ", "\n").replace("pub fn foo", "pub fn bar"),
        ] {
            if let Some(p) = predict(&rec, rec.key, &changed, spans) {
                assert!(!reusable_docs(&rec, rec.key, &changed, spans, Some(6), &p));
            }
        }
    }

    #[test]
    fn derive_must_be_at_a_module_item_boundary() {
        let at_item = |before: &str, attrs: &str| {
            let text = format!("{before}{attrs}pub struct Example {{}} /*zust:pm*/");
            derive_item(text.as_bytes(), before.len(), before.len() + attrs.len())
        };
        let head = "# [derive (Clone ) ] ";
        assert!(at_item("", head));
        assert!(at_item("mod m {\n", head));
        for before in ["f! {\n", "macro_rules! f {\n", "fn f() {\n", "#[attr(\n", "/*\n", "let s = r#\"\n"] {
            assert!(!at_item(before, head), "{before:?}");
        }
        assert!(!at_item("", "# [derive (Clone ) ] # [attr ( [x] "));
    }

    #[test]
    fn mapped_body_literals_match_a_fresh_preparation() {
        let src = concat!(
            "mod ui { pub fn input(n: i32) -> i32 { n } }\n",
            "fn app() { let id = ui::input(0); let value = init(| | 0); println!(\"Count: {0}\", value); }\n",
            "pub mod dep { pub fn id() -> i32 { 0 } }\n",
        );
        let mut memo = crate::prep::PrepMemo::default();
        memo.spec_keep = true;
        memo.expanded = true;
        memo.rmeta_from = 2;
        let crates = vec!["dep".to_string()];
        let spans = MacroSpans::new(0);
        crate::prep::prep_with_spans(src, &crates, &mut Vec::new(), None, &mut memo, Some(&mut spans.clone())).unwrap();
        let rec = memo.spec_new.unwrap();
        let identical = predict(&rec, rec.key, src, Some(&spans)).unwrap();
        assert!(reusable(&rec, rec.key, src, Some(&spans), Some(2), &identical));
        let label = src.replace("Count", "Value");
        for input in [label.clone(), label.replace("| | 0", "| | 7"), src.replace("input(0)", "input(9)")] {
            let predicted = mapped_literals(&rec, &input, Some(&spans)).unwrap();
            assert_eq!(predict(&rec, rec.key, &input, Some(&spans)).unwrap(), predicted);
            verify_docs(&input, &crates, None, Some(spans.clone()), Some(2), &predicted);
        }
        for input in [
            src.replace("Count", "Result"), src.replace("{0}", "{1}"), src.replace("| | 0", "| | a"),
            src.replace("input(0)", "input(20)"), src.replace("{ 0 }", "{ 4 }"), src.replace("Count", "Val\\n"),
            src.replace("ui::input", "ui::other"), src.replace("let id", "let ix"),
            src.replace("Count", "Write"), src.replace("Count", "use x"), src.replace("Count", "a fmt"),
        ] {
            assert!(mapped_literals(&rec, &input, Some(&spans)).is_none(), "{input}");
        }
        assert!(mapped_literals(&rec, &label, None).is_none());
    }

    #[test]
    fn literal_call_argument_reuse_matches_full_preparation() {
        let crates = vec!["dep".to_string()];
        for (call, ok) in [("call", true), ("m::call", true), ("call!", false), ("x + ", false)] {
            let src = format!("fn run() {{\n    let a = make();\n    println!(\"first message\");\n    {call}(1,\n        a.limit,\n    );\n}}\npub mod dep {{\n    pub fn f() {{ fn nested() {{}} nested(); }}\n}}\n");
            let mut memo = crate::prep::PrepMemo::default();
            memo.expanded = true;
            memo.spec_keep = true;
            memo.rmeta_from = 7;
            memo.spec_compiler = 7;
            crate::prep::prep(&src, &crates, &mut vec![], None, &mut memo).unwrap();
            let rec = memo.spec_new.unwrap();
            for (value, plain) in [("1.5", true), ("42", true), ("a.next", false), ("f()", false), ("1.0, 2", false)] {
                let changed = src.replace("a.limit", value);
                let prediction = predict(&rec, rec.key, &changed, None).unwrap();
                let reuse = |key, own| reusable_argument(&rec, key, &changed, None, None, &prediction, own);
                assert_eq!(reuse(rec.key, 7), ok && plain, "{changed}");
                if ok && plain {
                    verify_docs(&changed, &crates, None, None, None, &prediction);
                    assert!(!reuse(rec.key + 1, 7));
                    assert!(!reuse(rec.key, 4));
                    for (earlier, valid) in [("another message", true), ("{}", false), ("a\\\\0", false)] {
                        let updated = changed.replace("first message", earlier);
                        if let Some(next) = predict(&rec, rec.key, &updated, None) {
                            assert_eq!(reusable_argument(&rec, rec.key, &updated, None, None, &next, 7), valid);
                            if valid { verify_docs(&updated, &crates, None, None, None, &next); }
                        } else {
                            assert!(!valid);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn prepare_a_new_statement_without_changing_the_rest_of_the_crate() {
        let crates = vec!["dep".to_string()];
        let src = "fn run() {\n    let x = 1;\n}\npub mod dep {\n    pub fn noop() { fn nested() {} nested(); }\n}\n";
        let mut memo = crate::prep::PrepMemo::default();
        memo.expanded = true;
        memo.spec_keep = true;
        memo.rmeta_from = 3;
        memo.spec_compiler = 7;
        crate::prep::prep(src, &crates, &mut vec![], None, &mut memo).unwrap();
        let rec = memo.spec_new.unwrap();
        for line in ["let _ = 10u64;", "let _ = core::convert::identity(19);", "let _ = std::hint::black_box(32usize);"] {
            let changed = src.replace("    let x", &format!("    {line}\n    let x"));
            let prediction = predict(&rec, rec.key, &changed, None).unwrap();
            assert!(reusable_statement(&rec, rec.key, &changed, None, None, &prediction, &crates, 4), "{line}");
            verify_docs(&changed, &crates, None, None, None, &prediction);
            assert!(!reusable_statement(&rec, rec.key + 1, &changed, None, None, &prediction, &crates, 4));
        }
    }

    #[test]
    fn isolated_statements_require_an_unambiguous_path_and_function() {
        let stmt = "let _ = std::hint::test_call(7u8);\n";
        let check = |before: &str, line: &str, after: &str, deps: &[String]| {
            let src = format!("{before}fn run() {{\n{line}{after}}}\n");
            let start = src.find(line).unwrap();
            isolated_statement(&src, start, start + line.len(), src.lines().count(), deps).is_some()
        };
        assert!(check("", stmt, "", &[]));
        assert!(check("use std::io;\n", stmt, "", &[]));
        for before in ["mod std {}\n", "use x as std;\n", "use x::std::{self};\n", "use x::{std::{self}};\n", "use x::*;\n",
                       "fn test_call(_: u8) {}\n", "mod m {\n", "invoke! {\n", "/*\n", "const S: &str = r#\"\n"] {
            assert!(!check(before, stmt, "", &[]), "{before}");
        }
        assert!(!check("", stmt, "use stuff::*;\n", &[]));
        assert!(!check("", stmt, "use x::std;\n", &[]));
        assert!(!check("", stmt, "let _ = test_call();\n", &[]));
        assert!(!check("", stmt, "", &["std".to_owned()]));
        for line in ["let value = 1;\n", "let _ = x::y::z(7);\n", "let _ = std::fmt::format!(3);\n",
                     "let _ = std::env::var_os(7u32);\n", "let _ = core::vars_os::test_call(7);\n",
                     "let _ = std::mem::f(x);\n", "let _ = 1; use z;\n", "let _ = 0x1;\n", "let _ = 1.5;\n"] {
            assert!(!check("", line, "", &[]), "{line}");
        }
    }

    #[test]
    fn verified_decimal_edits_keep_preparation_and_positions() {
        let src = "fn f() {\n    let value = add(17u32, 5);\n}\npub mod dep {\n    pub fn a() {}\n}\n";
        let crates = vec!["dep".to_string()];
        let changed = src.replace("17", "28");
        let prep = |src: &str| {
            let mut memo = crate::prep::PrepMemo::default();
            memo.expanded = true;
            memo.spec_keep = true;
            memo.rmeta_from = 3;
            memo.spec_compiler = 7;
            let mut fix = vec![];
            let text = crate::prep::prep(src, &crates, &mut fix, None, &mut memo).unwrap();
            (text, fix, memo.spec_new.unwrap())
        };
        let (_, _, mut rec) = prep(src);
        let (expected, fix, other) = prep(&changed);
        let mut prediction = predict(&rec, rec.key, &changed, None).unwrap();
        assert_eq!(prediction.text, expected);
        assert_eq!(prediction.fix, fix);
        assert_eq!(prediction.spans, other.spans_out);
        assert_eq!(rec.pure_lines, Some(usize::MAX));
        assert!(reusable(&rec, rec.key, &changed, None, None, &prediction));
        rec.pure_lines = None;
        assert!(!reusable(&rec, rec.key, &changed, None, Some(3), &prediction));
        rec.pure_lines = Some(3);
        let mut bytes = rec.to_bytes();
        let rec = PrepRecord::from_bytes(&bytes).unwrap();
        bytes[MAGIC.len() + 2] ^= 1;
        assert!(PrepRecord::from_bytes(&bytes).is_none());
        assert!(reusable(&rec, rec.key, &changed, None, Some(3), &prediction));
        assert!(!reusable(&rec, rec.key, &changed, None, Some(2), &prediction));
        assert!(!reusable(&rec, rec.key, &changed, Some(&MacroSpans::new(2021)), Some(3), &prediction));
        assert!(!reusable(&rec, rec.key ^ 1, &changed, None, Some(3), &prediction));
        assert_ne!(key(7, &crates, None, true, true, true), key(8, &crates, None, true, true, true));
        let mut compact = rec.clone();
        compact.scope = Some(Box::new(ModuleScopeSource { source: src.to_string(), offsets: Default::default() }));
        assert!(!reusable(&compact, rec.key, &changed, None, Some(3), &prediction));
        prediction.scope = Some(Box::new(ModuleScopeSource { source: changed.clone(), offsets: Default::default() }));
        assert!(reusable(&compact, rec.key, &changed, None, Some(3), &prediction));
        prediction.scope.as_mut().unwrap().source.push(' ');
        assert!(!reusable(&compact, rec.key, &changed, None, Some(3), &prediction));
        prediction.scope = None;
        prediction.fix.push((2, 2, 1));
        assert!(!reusable(&rec, rec.key, &changed, None, Some(3), &prediction));
    }

    #[test]
    fn nested_recording_preserves_reads_and_disables_reuse() {
        let mut cfg = crate::cfg::CfgSet::default();
        cfg.env.push(("OUT_DIR".into(), "target/out".into()));
        let ((_, clear), out) = crate::cfg::recording_out_dir_read(true, || recorded(|| cfg.env_var("OUT_DIR")));
        assert!(out && !clear);
        let ((_, clear), reads) = crate::cfg::recording_env_reads(|| recorded(|| cfg.env_var("ZUST_PREP_TEST_VALUE")));
        assert!(!clear);
        assert_eq!(reads, vec![("ZUST_PREP_TEST_VALUE".to_string(), std::env::var("ZUST_PREP_TEST_VALUE").ok())]);
    }

    #[test]
    fn digits_in_plain_strings_are_part_of_the_initializer() {
        let src = "fn f() {\nlet x = \"trial 17\";\n}";
        let at = src.find("17").unwrap();
        assert!(decimal_statement(src, at, at + 2).is_some());
        for src in [
            "fn f() {\nlet x17 = \"example\";\n}",
            "fn f() {\nlet x = \"\\x17\";\n}",
            "fn f() {\nlet x = r\"trial 17\";\n}",
            "fn f() {\nlet x = \"trial 17\" + \"x\";\n}",
        ] {
            let at = src.find("17").unwrap();
            assert!(decimal_statement(src, at, at + 2).is_none(), "{src}");
        }
    }

    #[test]
    fn decimal_edits_need_a_plain_statement() {
        for source in [
            "fn f() { /*\nlet x = 17;\n*/ }",
            "fn f() { let s = r#\"\nlet x = 17;\n\"#; }",
            "fn f() { call! {\nlet x = 17;\n} }",
            "fn f() {\nlet x = call!(17);\n}",
            "fn f() {\nlet x = 0x17;\n}",
            "fn f() {\nlet x = y.17;\n}",
            "fn f() {\nlet x = foo17;\n}",
            "fn f() {\nlet x = 17.2;\n}",
            "fn f() {\nlet x = 17; let y = 2;\n}",
            "fn f() {\n#[cfg(unix)]\nlet x = 17;\n}",
        ] {
            let at = source.find("17").unwrap();
            assert_eq!(decimal_statement(source, at, at + 2), None, "{source}");
        }
    }

    #[test]
    fn free_function_renames_still_verify_module_collisions() {
        let crates = vec!["dep".to_string()];
        let prepare = |src: &str, previous: Option<PrepRecord>| {
            let mut memo = crate::prep::PrepMemo::default();
            memo.expanded = true;
            memo.spec_keep = true;
            memo.spec_record = previous;
            let mut fix = vec![];
            let text = crate::prep::prep(src, &crates, &mut fix, None, &mut memo).unwrap();
            (text, fix, memo)
        };
        let src = "fn run() { a::read(); }\nmod a {\n    pub fn read() {}\n}\nmod b {\n    pub fn read() {}\n}\npub mod dep {\n    pub fn read() {}\n}\n";
        let changed = src.replacen("read(", "read_input(", 2);
        let (_, _, old) = prepare(src, None);
        let before = old.spec_new.unwrap();
        let (expected, shifts, _) = prepare(&changed, None);
        let prediction = predict(&before, before.key, &changed, None).unwrap();
        assert!(!reusable_member(&before, before.key, &changed, None, None, &prediction, &crates));
        assert_eq!(prediction.text, expected);
        assert_eq!(prediction.fix, shifts);
        let (_, _, mut verified) = prepare(&changed, Some(before));
        assert_eq!(verified.finish_speculation(), Some(true));
        // The reverse edit brings the collision back. The source lines are
        // no longer the right answer and the full preparation must win.
        let (expected, shifts, _) = prepare(src, None);
        let (_, _, mut verify) = prepare(src, verified.spec_new);
        assert_eq!(verify.finish_speculation(), Some(false));
        let mut fix = vec![];
        let text = crate::prep::prep(src, &crates, &mut fix, None, &mut verify).unwrap();
        assert_eq!((text, fix), (expected, shifts));
        let (_, _, previous) = prepare("fn café() {}", None);
        let prev = previous.spec_new.unwrap();
        assert!(predict(&prev, prev.key, "fn cafè_1() {}", None).is_none());
    }

    #[test]
    fn method_edits_move_offsets_and_keep_similarly_named_fields() {
        let crates = vec!["dep".to_string()];
        let prepare = |src: &str| {
            let mut memo = crate::prep::PrepMemo::default();
            memo.expanded = true;
            memo.spec_keep = true;
            crate::prep::prep(src, &crates, &mut vec![], None, &mut memo).unwrap();
            memo.spec_new.unwrap()
        };
        let src = "pub mod dep {\nstruct S { count: u32 }\nimpl S {\n    fn count(&self) -> u32 { self.count }\n}\nfn use_it(s: S) -> u32 { s.count() + s.count() }\n}\n";
        let longer = src.replace("count(", "count_total(");
        for (old, new) in [(src, longer.as_str()), (longer.as_str(), src)] {
            let before = prepare(old);
            let full = prepare(new);
            let predicted = predict(&before, before.key, new, None).unwrap();
            assert!(reusable_member(&before, before.key, new, None, None, &predicted, &crates));
            assert_eq!(predicted.text, full.text);
            assert_eq!(predicted.fix, full.fix);
            assert_eq!(predicted.scope, full.scope);
            assert!(predicted.text.contains("self.count }"));
            assert!(!reusable_member(&before, before.key, new, None, Some(1), &predicted, &crates));
        }
        let rec = prepare(src);
        for changed in [
            src.replacen("count(", "count_total(", 1),
            longer.replace("self.count", "self.count_total"),
            longer.replace("count_total", "count__total"),
            longer.replace("count_total", "count_total_2 "),
            longer.replace("self.count", "0"),
        ] {
            assert!(predict_method(&rec, &changed, None).is_none(), "{changed}");
        }
        for old in [
            "fn read(x: i32) -> i32 { x }\n",
            "impl A {\nfn read(&self) {}\nfn read_all(&self) {}\n}\n",
            "impl A {\nfn read(&self) {}\n}\nconst X: &str = \"a.read()\";\n",
        ] {
            let old = format!("pub mod dep {{\n{old}}}\n");
            assert!(predict_method(&prepare(&old), &old.replace("read(", "read_all("), None).is_none());
        }
    }


    #[test]
    fn member_reuse_requires_a_complete_isolated_rename() {
        let crates = vec!["dep".to_string()];
        let prepare = |src: &str| {
            let mut memo = crate::prep::PrepMemo::default();
            memo.expanded = true;
            memo.spec_keep = true;
            crate::prep::prep(src, &crates, &mut vec![], None, &mut memo).unwrap();
            memo.spec_new.unwrap()
        };
        let name = "count_v1";
        let next = "count_v2";
        for body in [
            "pub struct S { pub count_v1: u32 }\nfn f() -> S { S { count_v1: 0 } }",
            "pub struct S;\nimpl S { pub fn count_v1(&self) {} }\nfn f() { S.count_v1(); }",
            "struct S { count_v1: u8 }\nimpl S { fn desc() -> &'static str { \"S { count_v1, tag }\" } }",
        ] {
            let before = format!("pub mod dep {{\n{body}\n}}\n");
            let after = before.replace(name, next);
            let rec = prepare(&before);
            let full = prepare(&after);
            let guess = predict(&rec, rec.key, &after, None).unwrap();
            assert!(reusable_member(&rec, rec.key, &after, None, None, &guess, &crates), "{body}");
            assert_eq!((&guess.text, &guess.scope, &guess.fix, &guess.spans), (&full.text, &full.scope, &full.fix, &full.spans_out));
            for bad in [before.replacen(name, next, 1), before.replace(name, "total_v2"), before.replace(name, "count_v12")] {
                assert!(!reusable_member(&rec, rec.key, &bad, None, None, &guess, &crates), "{bad}");
            }
            assert!(!reusable_member(&rec, rec.key, &after, None, Some(3), &guess, &crates));
        }
        for body in [
            "struct S { count_v1: u32, count_v2: u32 }",
            "struct S { count_v1: u32 }\nfn f() { let count_v1 = 0; }",
            "struct S { count_v1: u32 }\nconst X: &str = \"count_v1\";",
            "fn f() { let x = \"S { count_v1, tag }\"; }",
        ] {
            let before = format!("pub mod dep {{\n{body}\n}}\n");
            let after = before.replace(name, next);
            let rec = prepare(&before);
            if let Some(guess) = predict(&rec, rec.key, &after, None) {
                assert!(!reusable_member(&rec, rec.key, &after, None, None, &guess, &crates), "{body}");
            }
        }
    }

    #[test]
    fn predict_repeated_field_renames_in_expanded_lines() {
        let input = "pub mod dep {\nstruct Row { amount: u32 } impl Row { fn read(&self) -> u32 { self.amount } }\n}\n";
        let after = input.replace("amount", "number");
        let crates = vec!["dep".to_string()];
        let prepare = |src: &str| {
            let mut memo = crate::prep::PrepMemo::default();
            memo.expanded = true;
            memo.spec_keep = true;
            let mut fix = vec![];
            let text = crate::prep::prep(src, &crates, &mut fix, None, &mut memo).unwrap();
            (text, fix, memo.spec_new.unwrap())
        };
        let (_, _, mut rec) = prepare(input);
        let (expected, fix, full) = prepare(&after);
        let guess = predict(&rec, rec.key, &after, None).unwrap();
        assert_eq!(guess.text, full.text);
        assert_eq!(guess.fix, full.fix);
        assert_eq!(guess.scope, full.scope);
        assert!(predict(&rec, rec.key, &input.replacen("amount", "number", 1), None).is_none());
        assert!(predict(&rec, rec.key, &input.replace("amount", "value"), None).is_none());

        rec.text.push_str("\nfn stale() {}\n");
        let mut memo = crate::prep::PrepMemo::default();
        memo.expanded = true;
        memo.spec_keep = true;
        memo.spec_record = Some(rec);
        let mut actual_fix = vec![];
        let _ = crate::prep::prep(&after, &crates, &mut actual_fix, None, &mut memo).unwrap();
        assert_eq!(memo.finish_speculation(), Some(false));
        actual_fix.clear();
        let text = crate::prep::prep(&after, &crates, &mut actual_fix, None, &mut memo).unwrap();
        assert_eq!((text, actual_fix), (expected, fix));
    }

    #[test]
    fn shifted_macro_lines_are_verified_before_hoisting() {
        let crates = vec!["dep".to_string()];
        let input = |padding: &str, line: u32| format!(
            "pub mod dep {{\nfn helper() {{\n{padding}}}\nfn run() {{ if {line}u32 > 0 {{ static N: u32 = {line}u32; }} }}\n}}\n"
        );
        let prepare = |src: &str, previous: Option<PrepRecord>| {
            let mut memo = crate::prep::PrepMemo::default();
            memo.expanded = true;
            memo.spec_keep = true;
            memo.spec_record = previous;
            let mut fix = vec![];
            let text = crate::prep::prep(src, &crates, &mut fix, None, &mut memo).unwrap();
            (text, fix, memo.spec_new.unwrap())
        };
        let old = input("", 10);
        let new = input("\n", 11);
        for (from, to) in [(&old, &new), (&new, &old)] {
            let (_, _, rec) = prepare(from, None);
            let (expected, fix, full) = prepare(to, None);
            assert!(predict(&rec, rec.key, to, None).is_none());
            let mid = predict_mid(&rec, rec.key, to, None).unwrap();
            assert_eq!(mid.text, full.mid.as_ref().unwrap().text);
            let (actual, actual_fix, next) = prepare(to, Some(rec.clone()));
            assert_eq!((actual, actual_fix), (expected.clone(), fix.clone()));
            assert_eq!(next.input, *to);
            // A stale prediction must not be visible to analysis.
            let mut stale = rec;
            stale.mid.as_mut().unwrap().text.push_str("\nfn stale() {}\n");
            let (actual, actual_fix, _) = prepare(to, Some(stale));
            assert_eq!((actual, actual_fix), (expected, fix));
        }
        assert!(shifted_literals("9u32\n", "\n10u32\n").is_none());
        assert!(shifted_literals("10u32\n", "\n12u32\n").is_none());
        assert!(shifted_literals("10u32\n", "\n11i32\n").is_none());
    }
}
