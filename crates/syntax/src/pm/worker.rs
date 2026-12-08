//! Transport for the experimental zustc-built proc-macro worker. The corresponding worker source is in zago.

use super::{Kind, Lib};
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
    Worker { path: PathBuf, macros: Vec<(String, Kind)> },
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
    Worker(Arc<Mutex<Worker>>),
}

/// A worker belongs to a single workspace build and starts only on the first expansion.
#[derive(Default)]
pub struct Workers(BTreeMap<PathBuf, Arc<Mutex<Worker>>>);

impl Workers {
    pub fn load(&mut self, name: &str, artifact: &Artifact, time: bool) -> Result<Lib, String> {
        match artifact {
            Artifact::Dylib(path) => super::load(name, path),
            Artifact::Worker { path, macros } => {
                let worker = self.0.entry(path.clone()).or_insert_with(|| Arc::new(Mutex::new(Worker { path: path.clone(), process: None, time })));
                Ok(Lib { name: name.into(), backend: Backend::Worker(worker.clone()), macros: macros.clone(), via: vec![], named: true })
            }
        }
    }
}

#[derive(Debug)]
pub(super) struct Worker {
    path: PathBuf,
    process: Option<Process>,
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

    fn call(&mut self, request: &str) -> std::io::Result<String> {
        self.input.write_all(request.as_bytes())?;
        self.input.flush()?;
        let mut line = String::new();
        while self.output.read_line(&mut line)? != 0 {
            if line.starts_with("ZPM2\t") {
                return Ok(line);
            }
            line.clear();
        }
        Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "exited before replying"))
    }
}

impl Worker {
    pub(super) fn expand(&mut self, kind: Kind, name: &str, attr: Option<&str>, body: &str, env: &[(String, String)]) -> Result<String, String> {
        let start = Instant::now();
        let parse = |source: &str| source.parse::<TokenStream>().map_err(|e| format!("the input of `{name}` cannot be read as tokens: {e}"));
        let mut request = format!("ZPM2\t{}\t", kind.worker_export(name));
        encode_tokens(parse(body)?, &mut request);
        if let Some(attr) = attr {
            request.push('\t');
            encode_tokens(parse(attr)?, &mut request);
        }
        request.push('\n');
        let encoded = start.elapsed();
        if self.process.as_ref().is_none_or(|p| p.env != env) {
            let launch = Instant::now();
            self.process = Some(Process::start(&self.path, env).map_err(|e| format!("proc-macro worker {}: {e}", self.path.display()))?);
            if self.time {
                eprintln!("  started proc-macro worker for {name}: {:.2} ms", ms(launch.elapsed()));
            }
        }
        let call = Instant::now();
        let reply = self.process.as_mut().expect("worker started").call(&request).map_err(|e| format!("proc-macro worker for `{name}`: {e}"))?;
        let round_trip = call.elapsed();
        let decoded_at = Instant::now();
        let (nanos, source) = reply.trim_end_matches(['\r', '\n']).strip_prefix("ZPM2\t").and_then(|r| r.split_once('\t'))
            .ok_or_else(|| format!("invalid answer from proc-macro worker for `{name}`"))?;
        let nanos: u64 = nanos.parse().map_err(|_| format!("invalid time from proc-macro worker for `{name}`"))?;
        let source = decode_hex(source).map_err(|e| format!("proc-macro worker for `{name}`: {e}"))?;
        let tokens: TokenStream = source.parse().map_err(|e| format!("invalid output of `{name}`: {e}"))?;
        if let Some(message) = standalone_compile_error(tokens.clone()) {
            return Err(message);
        }
        let output = render_tokens(tokens);
        if self.time {
            let execution = Duration::from_nanos(nanos);
            eprintln!("  expanded {name}: encode {:.2} ms, transfer and worker framing {:.2} ms, macro {:.2} ms, output {:.2} ms",
                ms(encoded), ms(round_trip.saturating_sub(execution)), ms(execution), ms(decoded_at.elapsed()));
        }
        Ok(output)
    }
}

/// Report a single `compile_error!` expansion at the invocation.
fn standalone_compile_error(tokens: TokenStream) -> Option<String> {
    let mut outer = tokens.into_iter();
    match (outer.next(), outer.next()) {
        (Some(TokenTree::Ident(name)), Some(TokenTree::Punct(bang))) if name == "compile_error" && bang.as_char() == '!' => {}
        _ => return None,
    }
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
        return Some(text);
    }
    Some(lit[start..end].to_string())
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Use the same spacing and literal rendering as the toolchain's FlatTree decoder.
fn render_tokens(tokens: TokenStream) -> String {
    let mut out = String::new();
    let mut stack = vec![(tokens.into_iter(), None)];
    while let Some((tokens, close)) = stack.last_mut() {
        match tokens.next() {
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
                out.push_str(&ident.to_string());
                out.push(' ');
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
    out
}

// The worker uses a single call-site span. Group records enclose their children; every source token is hex encoded.
fn encode_tokens(tokens: TokenStream, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for token in tokens {
        let (tag, text) = match token {
            TokenTree::Ident(t) => ('i', t.to_string()),
            TokenTree::Literal(t) => ('l', t.to_string()),
            TokenTree::Punct(t) => (if t.spacing() == Spacing::Joint { 'j' } else { 'p' }, t.as_char().to_string()),
            TokenTree::Group(group) => {
                out.push(match group.delimiter() {
                    Delimiter::Parenthesis => '(', Delimiter::Bracket => '[', Delimiter::Brace => '{', Delimiter::None => 'n',
                });
                out.push(';');
                encode_tokens(group.stream(), out);
                out.push_str(".;");
                continue;
            }
        };
        out.push(tag);
        for b in text.bytes() {
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
        }
        out.push(';');
    }
}

fn decode_hex(text: &str) -> Result<String, String> {
    let (pairs, tail) = text.as_bytes().as_chunks::<2>();
    if !tail.is_empty() {
        return Err("invalid hex in output".into());
    }
    let digit = |b| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    };
    let bytes = pairs.iter().map(|&[hi, lo]| Some((digit(hi)? << 4) | digit(lo)?))
        .collect::<Option<Vec<_>>>().ok_or("invalid hex in output")?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_renders_the_same_source_as_flat_tree() {
        let source = "/// doc\nfn r#type<'a>(x: &'a u8) { a::b!([1u8, 0xff, 1.2e-3f64, b'\\n', \"a\nb\", r##\"a\nb\"##]); }";
        let tokens: TokenStream = source.parse().unwrap();
        let transparent = proc_macro2::Group::new(Delimiter::None, tokens);
        let tokens: TokenStream = [TokenTree::Group(transparent)].into_iter().collect();
        let tree = super::super::parse_json(&super::super::flat(tokens.clone(), 6)).unwrap();
        assert_eq!(render_tokens(tokens), super::super::unflat(&tree, 6).unwrap());
    }
}
