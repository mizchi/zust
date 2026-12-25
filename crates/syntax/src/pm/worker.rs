//! Transport for the zustc-built proc-macro worker. The corresponding worker source is in zago.

use super::{Expansion, ExpansionError, InputSpan, Kind, Lib};
use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Hash)]
pub enum Artifact {
    Dylib(PathBuf),
    Worker { path: PathBuf, macros: Vec<(String, Kind)>, fallback: Option<DylibFallback> },
}

/// Build the compatible dylib lazily, using the same workspace plan as the native worker.
#[derive(Clone)]
pub struct DylibFallback(Arc<dyn Fn() -> Result<PathBuf, String> + Send + Sync>);

impl DylibFallback {
    pub fn new(build: impl Fn() -> Result<PathBuf, String> + Send + Sync + 'static) -> Self {
        Self(Arc::new(build))
    }
}

impl std::fmt::Debug for DylibFallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DylibFallback")
    }
}

impl std::hash::Hash for DylibFallback {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        state.write(b"lazy rustc fallback");
    }
}

impl Artifact {
    pub fn path(&self) -> &Path {
        match self {
            Self::Dylib(path) | Self::Worker { path, .. } => path,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum Backend {
    Dylib(PathBuf),
    Worker { worker: Arc<Mutex<Worker>>, fallback: Option<DylibFallback> },
}

/// A worker belongs to a single workspace build and starts only on the first expansion.
#[derive(Default)]
pub struct Workers(BTreeMap<PathBuf, Arc<Mutex<Worker>>>);

impl Workers {
    pub fn load(&mut self, name: &str, artifact: &Artifact, time: bool) -> Result<Lib, String> {
        match artifact {
            Artifact::Dylib(path) => super::load(name, path),
            Artifact::Worker { path, macros, fallback } => {
                let worker = self.0.entry(path.clone()).or_insert_with(|| Arc::new(Mutex::new(Worker {
                    path: path.clone(), process: None, dylib: None, time,
                })));
                let backend = Backend::Worker { worker: worker.clone(), fallback: fallback.clone() };
                Ok(Lib { name: name.into(), backend, cache: None, macros: macros.clone(), derive_helpers: vec![], via: vec![], named: true })
            }
        }
    }
}

#[derive(Debug)]
pub(super) struct Worker {
    pub(super) path: PathBuf,
    process: Option<Process>,
    pub(super) dylib: Option<PathBuf>,
    time: bool,
}

#[derive(Debug)]
struct Process {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    env: Vec<(String, String)>,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Process {
    fn start(path: &Path, env: &[(String, String)]) -> std::io::Result<Self> {
        let mut cmd = Command::new(path);
        cmd.envs(env.iter().map(|(key, value)| (key, value))).stdin(Stdio::piped()).stdout(Stdio::piped());
        if let Some((_, dir)) = env.iter().rev().find(|(key, _)| key == "CARGO_MANIFEST_DIR") {
            cmd.current_dir(dir);
        }
        let mut child = cmd.spawn()?;
        let input = child.stdin.take().expect("piped stdin");
        let output = BufReader::new(child.stdout.take().expect("piped stdout"));
        Ok(Self { child, input, output, env: env.to_vec() })
    }

    fn call(&mut self, request: &str) -> std::io::Result<Option<String>> {
        self.input.write_all(request.as_bytes())?;
        self.input.flush()?;
        let mut line = String::new();
        while self.output.read_line(&mut line)? != 0 {
            if line.starts_with("ZPM4\t") || line.starts_with("ZPM4_TEXT\t") {
                return Ok(Some(line));
            }
            if let Some(source) = line.trim_end_matches(['\r', '\n']).strip_prefix("ZPM4_PARSE\t") {
                let mut reply = String::new();
                let decoded = decode_hex(source).map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
                match decoded.parse::<TokenStream>() {
                    Ok(tokens) => {
                        reply.push_str("OK\t");
                        encode_tokens(tokens, &mut reply, TokenLocations::CallSite);
                    }
                    Err(_) => reply.push_str("ERR"),
                }
                reply.push('\n');
                self.input.write_all(reply.as_bytes())?;
                self.input.flush()?;
            }
            line.clear();
        }
        Ok(None)
    }

    fn exit_status(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        // The pipe can reach EOF just before the child is reaped. A worker can also close stdout
        // and keep running, so give the exit a short grace period before dropping the process.
        let started = Instant::now();
        loop {
            let status = self.child.try_wait()?;
            if status.is_some() || started.elapsed() >= Duration::from_millis(10) {
                return Ok(status);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// A valid macro response can reject its input. Only failures of the worker itself can select the other backend.
#[derive(Debug)]
enum ExpandError {
    Worker(String),
    Macro(ExpansionError),
}

impl std::fmt::Display for ExpandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Worker(text) => f.write_str(text),
            Self::Macro(error) => f.write_str(&error.message),
        }
    }
}

struct Reply {
    round_trip: Duration,
    nanos: u64,
    tokens: TokenStream,
    may_compile_error: bool,
    single_line_ascii: bool,
    source_len: usize,
    decoded_at: Instant,
    spans: Vec<(usize, InputSpan)>,
}

impl Worker {
    pub(super) fn expand_or_fallback(&mut self, kind: Kind, name: &str, attr: Option<&str>, body: &str, env: &[(String, String)], fallback: Option<&DylibFallback>) -> Result<Expansion, ExpansionError> {
        if let Some(path) = &self.dylib {
            return super::expand_dylib(path, name, attr, body, env).map(Into::into).map_err(Into::into);
        }
        match (self.expand(kind, name, attr, body, env), fallback) {
            (Err(ExpandError::Worker(error)), Some(fallback)) if super::server_path().is_some() => {
                let path = (fallback.0)().map_err(|fallback| format!("{error}; rustc fallback failed: {fallback}"))?;
                if self.time {
                    eprintln!("  {error}; falling back to rustc");
                }
                self.dylib = Some(path);
                super::expand_dylib(self.dylib.as_deref().unwrap(), name, attr, body, env)
                    .map(Into::into)
                    .map_err(|fallback| format!("{error}; rustc fallback: {fallback}").into())
            }
            (Err(ExpandError::Macro(error)), _) => Err(error),
            (Err(ExpandError::Worker(error)), _) => Err(error.into()),
            (Ok(output), _) => Ok(output),
        }
    }

    fn expand(&mut self, kind: Kind, name: &str, attr: Option<&str>, body: &str, env: &[(String, String)]) -> Result<Expansion, ExpandError> {
        let start = Instant::now();
        let parse = |source: &str| source.parse::<TokenStream>().map_err(|e| ExpandError::Macro(format!("the input of `{name}` cannot be read as tokens: {e}").into()));
        let mut request = format!("ZPM4\t{}\t", kind.worker_export(name));
        encode_invocation(parse(body)?, body, &mut request);
        request.push('\t');
        if let Some(attr) = attr {
            encode_invocation(parse(attr)?, attr, &mut request);
        }
        request.push('\t');
        encode_hex(body, &mut request);
        request.push('\t');
        encode_hex(attr.unwrap_or(""), &mut request);
        request.push('\n');
        let encoded = start.elapsed();
        let Reply { round_trip, nanos, tokens, may_compile_error, single_line_ascii, source_len, decoded_at, mut spans } = match self.exchange(name, &request, env) {
            Ok(reply) => reply,
            Err(error) => {
                self.process = None;
                return Err(match error {
                    ExpandError::Worker(error) => ExpandError::Worker(format!("proc-macro worker {} for `{name}`: {error}", self.path.display())),
                    error => error,
                });
            }
        };
        spans.retain(|(_, span)| {
            let source = if span.attribute { attr } else { Some(body) };
            source.and_then(|source| source.get(span.range.clone())).is_some()
        });
        if may_compile_error && let Some((offset, message)) = standalone_compile_error(tokens.clone()) {
            let span = spans.into_iter().find(|(at, _)| *at == offset).map(|(_, span)| span);
            return Err(ExpandError::Macro(ExpansionError { message, span }));
        }
        let output = render_tokens(tokens, spans, source_len, single_line_ascii);
        if self.time {
            let execution = Duration::from_nanos(nanos);
            eprintln!("  expanded {name}: encode {:.2} ms, transfer and worker framing {:.2} ms, macro {:.2} ms, output {:.2} ms",
                ms(encoded), ms(round_trip.saturating_sub(execution)), ms(execution), ms(decoded_at.elapsed()));
        }
        Ok(output)
    }

    fn exchange(&mut self, name: &str, request: &str, env: &[(String, String)]) -> Result<Reply, ExpandError> {
        let io_error = |e: std::io::Error| ExpandError::Worker(e.to_string());
        if self.process.as_ref().is_none_or(|p| p.env != env) {
            let launch = Instant::now();
            self.process = Some(Process::start(&self.path, env).map_err(|e| ExpandError::Worker(format!("could not start: {e}")))?);
            if self.time {
                eprintln!("  started proc-macro worker for {name}: {:.2} ms", ms(launch.elapsed()));
            }
        }
        let call = Instant::now();
        let process = self.process.as_mut().expect("worker started");
        let reply = match process.call(request) {
            Ok(Some(reply)) => reply,
            Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => return Err(io_error(error)),
            result => {
                let status = process.exit_status().map_err(io_error)?;
                if status.and_then(|s| s.code()) == Some(101) {
                    return Err(ExpandError::Macro(format!("the proc macro `{name}` panicked").into()));
                }
                let reason = result.err().map_or_else(|| "closed stdout before replying".into(), |error| error.to_string());
                let status = status.map_or_else(String::new, |status| format!(" ({status})"));
                return Err(ExpandError::Worker(format!("{reason}{status}")));
            }
        };
        let round_trip = call.elapsed();
        let decoded_at = Instant::now();
        let header_error = || ExpandError::Worker("invalid reply header".into());
        let reply = reply.strip_suffix('\n').ok_or_else(header_error)?.trim_end_matches('\r');
        let (payload, raw_text) = if let Some(payload) = reply.strip_prefix("ZPM4_TEXT\t") {
            (payload, true)
        } else {
            (reply.strip_prefix("ZPM4\t").ok_or_else(header_error)?, false)
        };
        let (nanos, payload) = payload.split_once('\t').ok_or_else(header_error)?;
        let nanos: u64 = nanos.parse().map_err(|_| ExpandError::Worker("invalid time in reply".into()))?;
        let (source, spans) = payload.rsplit_once('\t').ok_or_else(|| ExpandError::Worker("missing spans in reply".into()))?;
        let spans = output_spans(spans).ok_or_else(|| ExpandError::Worker("invalid input spans in reply".into()))?;
        let decoded;
        let source = if raw_text {
            source
        } else {
            decoded = decode_hex(source).map_err(ExpandError::Worker)?;
            decoded.as_str()
        };
        // Walking a clone can copy the entire token stream. Only inspect replies that can begin with compile_error.
        let first = source.trim_start();
        let may_compile_error = match first.as_bytes().first() {
            Some(b'c') => first.starts_with("compile_error"),
            Some(b'r') => first.starts_with("r#compile_error"),
            Some(&byte) if byte == b'/' || !byte.is_ascii() => first.contains("compile_error"),
            _ => false,
        };
        let single_line_ascii = !spans.is_empty() && source.is_ascii()
            && !source.as_bytes().contains(&b'\n') && !source.as_bytes().contains(&b'\r');
        let tokens: TokenStream = source.parse().map_err(|e| ExpandError::Worker(format!("invalid output tokens: {e}")))?;
        Ok(Reply { round_trip, nanos, tokens, may_compile_error, single_line_ascii, source_len: source.len(), decoded_at, spans })
    }
}

fn output_spans(field: &str) -> Option<Vec<(usize, InputSpan)>> {
    let mut spans = Vec::new();
    if field.is_empty() {
        return Some(spans);
    }
    for entry in field.strip_suffix(';')?.split(';') {
        let (output, entry) = entry.split_once(':')?;
        let output = output.parse().ok()?;
        let (source, range) = entry.split_once(':')?;
        let (start, end) = range.split_once(':')?;
        let attribute = match source {
            "a" => true,
            "b" => false,
            _ => return None,
        };
        if spans.last().is_some_and(|(previous, _)| *previous >= output) {
            return None;
        }
        spans.push((output, InputSpan { attribute, range: start.parse().ok()?..end.parse().ok()? }));
    }
    Some(spans)
}

/// Extract the location of the keyword and the message when the macro returns a single `compile_error!`.
fn standalone_compile_error(tokens: TokenStream) -> Option<(usize, String)> {
    let mut outer = tokens.into_iter();
    let offset = match (outer.next(), outer.next()) {
        (Some(TokenTree::Ident(name)), Some(TokenTree::Punct(bang))) if name == "compile_error" && bang.as_char() == '!' => name.span().byte_range().start,
        _ => return None,
    };
    let TokenTree::Group(group) = outer.next()? else { return None };
    match outer.next() {
        None => {}
        Some(TokenTree::Punct(semi)) if semi.as_char() == ';' && outer.next().is_none() => {}
        _ => return None,
    }
    let mut args = group.stream().into_iter();
    let TokenTree::Literal(lit) = args.next()? else { return None };
    match args.next() {
        None => {}
        Some(TokenTree::Punct(comma)) if comma.as_char() == ',' && args.next().is_none() => {}
        _ => return None,
    }
    let lit = lit.to_string();
    let (kind, start, end, suffix) = super::split_lit(&lit);
    if suffix != lit.len() || !matches!(kind & 255, 5 | 6) {
        return None;
    }
    if kind == 5 && let Ok(super::J::Str(text)) = super::parse_json(&lit) {
        return Some((offset, text));
    }
    Some((offset, lit[start..end].to_string()))
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Use the same spacing and literal rendering as the toolchain's FlatTree decoder.
fn render_tokens(tokens: TokenStream, spans: Vec<(usize, InputSpan)>, source_len: usize, single_line_ascii: bool) -> Expansion {
    use std::fmt::Write;

    let mut out = String::with_capacity(source_len);
    let mut rendered_spans = Vec::with_capacity(spans.len());
    let mut spans = spans.into_iter();
    let mut next_span = spans.next();
    let mut stack = vec![(tokens.into_iter(), None)];
    while let Some((tokens, close)) = stack.last_mut() {
        let token = tokens.next();
        if next_span.is_some() && let Some(token) = &token {
            // On an ASCII line the character column is already a byte offset.
            let start = if single_line_ascii { token.span().start().column } else { token.span().byte_range().start };
            // Some punctuation and literals are coalesced by the host parser.
            while next_span.as_ref().is_some_and(|(at, _)| *at < start) {
                next_span = spans.next();
            }
            if let Some((_, span)) = next_span.take_if(|(at, _)| *at == start) {
                rendered_spans.push((out.len(), span));
                next_span = spans.next();
            }
        }
        match token {
            Some(TokenTree::Group(group)) => {
                let close = match group.delimiter() {
                    Delimiter::Parenthesis => { out.push('('); Some(')') }
                    Delimiter::Brace => { out.push('{'); Some('}') }
                    Delimiter::Bracket => { out.push('['); Some(']') }
                    Delimiter::None => None,
                };
                stack.push((group.stream().into_iter(), close));
            }
            Some(TokenTree::Ident(ident)) => {
                let _ = write!(out, "{ident} ");
            }
            Some(TokenTree::Literal(literal)) if single_line_ascii => {
                let _ = write!(out, "{literal} ");
            }
            Some(TokenTree::Literal(literal)) => {
                let text = literal.to_string();
                if text.contains(['\r', '\n']) {
                    let (kind, start, end, suffix) = super::split_lit(&text);
                    super::lit_text(&mut out, (kind & 255) as u8, (kind >> 8) as usize, &text[start..end], &text[suffix..]);
                } else {
                    out.push_str(&text);
                }
                out.push(' ');
            }
            Some(TokenTree::Punct(punct)) => {
                out.push(punct.as_char());
                if punct.spacing() == Spacing::Alone {
                    out.push(' ');
                }
            }
            None => {
                if let Some(close) = *close {
                    out.push(close);
                }
                stack.pop();
                if !stack.is_empty() {
                    out.push(' ');
                }
            }
        }
    }
    out.truncate(out.trim_end().len());
    Expansion { text: out, spans: rendered_spans }
}

#[derive(Clone, Copy)]
enum TokenLocations<'a> {
    CallSite,
    AsciiLines(&'a [usize]),
    ByteRanges,
}

fn encode_invocation(tokens: TokenStream, source: &str, out: &mut String) {
    if source.is_ascii() {
        let lines = std::iter::once(0).chain(source.match_indices('\n').map(|(index, _)| index + 1)).collect::<Vec<_>>();
        encode_tokens(tokens, out, TokenLocations::AsciiLines(&lines));
    } else {
        encode_tokens(tokens, out, TokenLocations::ByteRanges);
    }
}

// Group records enclose their children. Each record carries a byte range in its input stream.
fn encode_tokens(tokens: TokenStream, out: &mut String, locations: TokenLocations<'_>) {
    use std::fmt::Write;
    let mut text = String::new();
    for token in tokens {
        // TokenStream::from_str returns call-site spans, so it needs no location in the parsed fragment.
        let range = match locations {
            TokenLocations::CallSite => 0..0,
            TokenLocations::AsciiLines(lines) => {
                let span = token.span();
                let offset = |at: proc_macro2::LineColumn| lines[at.line.saturating_sub(1)] + at.column;
                offset(span.start())..offset(span.end())
            }
            TokenLocations::ByteRanges => token.span().byte_range(),
        };
        text.clear();
        let tag = match token {
            TokenTree::Ident(t) => {
                let _ = write!(text, "{t}");
                'i'
            }
            TokenTree::Literal(t) => {
                let _ = write!(text, "{t}");
                'l'
            }
            TokenTree::Punct(t) => {
                text.push(t.as_char());
                if t.spacing() == Spacing::Joint { 'j' } else { 'p' }
            }
            TokenTree::Group(group) => {
                let tag = match group.delimiter() {
                    Delimiter::Parenthesis => '(', Delimiter::Bracket => '[', Delimiter::Brace => '{', Delimiter::None => 'n',
                };
                let _ = write!(out, "{tag}{}:{}:;", range.start, range.end);
                encode_tokens(group.stream(), out, locations);
                out.push_str(".;");
                continue;
            }
        };
        let _ = write!(out, "{tag}{}:{}:", range.start, range.end);
        encode_hex(&text, out);
        out.push(';');
    }
}

fn encode_hex(text: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for b in text.bytes() {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 15) as usize] as char);
    }
}

fn decode_hex(text: &str) -> Result<String, String> {
    const DIGITS: [u8; 256] = {
        let mut digits = [u8::MAX; 256];
        let mut i = 0;
        while i < 10 {
            digits[b'0' as usize + i] = i as u8;
            i += 1;
        }
        while i < 16 {
            digits[b'a' as usize + i - 10] = i as u8;
            digits[b'A' as usize + i - 10] = i as u8;
            i += 1;
        }
        digits
    };
    let (pairs, tail) = text.as_bytes().as_chunks::<2>();
    if !tail.is_empty() {
        return Err("invalid hex in output".into());
    }
    let mut bytes = vec![0; pairs.len()];
    for (byte, &[hi, lo]) in bytes.iter_mut().zip(pairs) {
        let hi = DIGITS[hi as usize];
        let lo = DIGITS[lo as usize];
        if (hi | lo) > 15 {
            return Err("invalid hex in output".into());
        }
        *byte = (hi << 4) | lo;
    }
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn failed_worker_reports_the_phase_and_can_start_again() {
        use std::os::unix::fs::PermissionsExt;

        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("zust-worker-recovery-{}-{now}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("worker");
        let script = |source| {
            std::fs::write(&path, source).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        };
        // A NUL path fails at spawn even on hosts where an exec error is reported by the child.
        let mut worker = Worker { path: PathBuf::from("\0"), process: None, dylib: None, time: false };
        let err = worker.expand(Kind::Bang, "probe", None, "", &[]).unwrap_err().to_string();
        assert!(err.contains("start"), "{err}");
        worker.path = path.clone();
        let mut expand = || worker.expand(Kind::Bang, "probe", None, "", &[]);

        script("#!/bin/sh\nread -r request\nexit 17\n");
        let err = expand().unwrap_err().to_string();
        assert!(err.contains("closed stdout") && err.contains("17"), "{err}");

        script("#!/bin/sh\nread -r request\nexit 101\n");
        assert!(matches!(expand(), Err(ExpandError::Macro(ref error)) if error.message.contains("panicked")));

        script("#!/bin/sh\nread -r request\nprintf 'ZPM4\\tbad\\t00\\t\\n'\n");
        let err = expand().unwrap_err().to_string();
        assert!(err.contains("invalid time"), "{err}");

        script(concat!(
            "#!/bin/sh\nread -r request\nprintf 'ZPM4\\t0\\t3432\\t\\n'\n",
            "read -r request\nprintf 'ZPM4_TEXT\\t0\\t\"a\\tb\"\\t\\n'\n",
        ));
        assert_eq!(expand().unwrap().text, "42");
        assert_eq!(expand().unwrap().text, "\"a\tb\"");
        drop(worker);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn worker_renders_the_same_source_as_flat_tree() {
        let source = "/// doc\nfn r#type<'a>(x: &'a u8) { a::b!([1u8, 0xff, 1.2e-3f64, b'\\n', \"a\nb\", r##\"a\nb\"##]); }";
        let tokens: TokenStream = source.parse().unwrap();
        let transparent = proc_macro2::Group::new(Delimiter::None, tokens);
        let tokens: TokenStream = [TokenTree::Group(transparent)].into_iter().collect();
        let tree = super::super::parse_json(&super::super::flat(tokens.clone(), 6)).unwrap();
        assert_eq!(render_tokens(tokens, Vec::new(), source.len(), false).text, super::super::unflat(&tree, 6).unwrap());
    }

    #[test]
    fn worker_renders_retained_spans_at_their_output_tokens() {
        for (source, single_line_ascii) in [
            ("f::g(1,target)", true),
            ("f::g(\"é\",target)", false),
            ("f::g(1,\n  target)", false),
        ] {
            let input = InputSpan { attribute: true, range: 7..13 };
            let spans = vec![(source.find("target").unwrap(), input)];
            let output = render_tokens(source.parse().unwrap(), spans, source.len(), single_line_ascii);
            let [(offset, input)] = &output.spans[..] else { panic!("{:?}", output.spans) };
            assert_eq!(Some(*offset), output.text.find("target"));
            assert!(input.attribute);
            assert_eq!(input.range, 7..13);
        }
    }

    #[test]
    fn invocation_records_keep_original_byte_ranges() {
        for source in ["/// docs\r\nf!(one,\n two)", "f!(é,\n β)"] {
            let mut recorded = String::new();
            encode_invocation(source.parse().unwrap(), source, &mut recorded);
            let mut expected = String::new();
            encode_tokens(source.parse().unwrap(), &mut expected, TokenLocations::ByteRanges);
            assert_eq!(recorded, expected);
        }
    }
}
