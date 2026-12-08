//! Error handling the way services write it: library-style error enums with thiserror's derive (`#[error]`,
//! `#[from]`, `#[source]`, `transparent`), and an application layer on anyhow (`context`, `bail!`, `ensure!`,
//! downcasting, the source chain). The work is many small derive expansions, `?` with `From`, and `dyn Error`.

use anyhow::{anyhow, bail, ensure, Context, Result};
use std::collections::HashMap;
use std::fmt;
use thiserror::Error;

#[derive(Error, Debug, Clone, PartialEq)]
pub enum ParseError {
    #[error("line {line}: expected `key = value`, found {found:?}")]
    MissingEquals { line: usize, found: String },
    #[error("line {line}: empty key")]
    EmptyKey { line: usize },
    #[error("line {0}: unterminated string")]
    Unterminated(usize),
    #[error("line {line}: invalid number {text:?}")]
    BadNumber {
        line: usize,
        text: String,
        #[source]
        cause: std::num::ParseIntError,
    },
}

// (`#[from]` and `#[source]` are on fields of struct-like variants, not tuple variants (`Parse(#[from] ParseError)`):
// for those thiserror writes `ConfigError::Parse { 0: source }`, which zustc does not read yet (mizchi/zust#1341))
#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("could not parse the configuration")]
    Parse {
        #[from]
        source: ParseError,
    },
    #[error("missing required key `{0}`")]
    Missing(&'static str),
    #[error("`{key}` must be between {min} and {max}, got {got}")]
    OutOfRange { key: &'static str, min: i64, max: i64, got: i64 },
    #[error(transparent)]
    Io {
        #[from]
        source: std::io::Error,
    },
    #[error("unknown section [{0}]")]
    UnknownSection(String),
}

#[derive(Error, Debug)]
#[error("request {id} failed with status {status}")]
pub struct HttpError {
    pub id: u32,
    pub status: u16,
    #[source]
    pub source: Option<TransportError>,
}

#[derive(Error, Debug)]
pub enum TransportError {
    #[error("connection refused by {host}")]
    Refused { host: String },
    #[error("timed out after {0} ms")]
    Timeout(u64),
    #[error("tls: {0}")]
    Tls(String),
}

#[derive(Error, Debug)]
pub enum ServiceError {
    #[error("config: {source}")]
    Config {
        #[from]
        source: ConfigError,
    },
    #[error("http: {source}")]
    Http {
        #[from]
        source: HttpError,
    },
    #[error("user {user} is not allowed to {action}")]
    Forbidden { user: String, action: String },
    #[error("rate limited, retry in {retry_in}s")]
    RateLimited { retry_in: u32 },
    #[error("internal: {0}")]
    Internal(String),
}

#[derive(Error, Debug, PartialEq, Eq)]
pub enum ValidationError {
    #[error("name is empty")]
    EmptyName,
    #[error("name {0:?} is longer than {1}")]
    NameTooLong(String, usize),
    #[error("age {0} is not plausible")]
    Age(u32),
    #[error("email {0:?} has no `@`")]
    Email(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Int(i64),
    Str(String),
    Bool(bool),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Int(i) => write!(f, "{i}"),
            Value::Str(s) => write!(f, "{s:?}"),
            Value::Bool(b) => write!(f, "{b}"),
        }
    }
}

pub type Section = HashMap<String, Value>;

pub fn parse(text: &str) -> std::result::Result<Vec<(String, Section)>, ParseError> {
    let mut out: Vec<(String, Section)> = vec![("root".to_string(), Section::new())];
    for (i, raw) in text.lines().enumerate() {
        let line = i + 1;
        let l = raw.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some(name) = l.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            out.push((name.to_string(), Section::new()));
            continue;
        }
        let (k, v) = l.split_once('=').ok_or_else(|| ParseError::MissingEquals { line, found: l.to_string() })?;
        let k = k.trim();
        if k.is_empty() {
            return Err(ParseError::EmptyKey { line });
        }
        let v = v.trim();
        let value = if let Some(rest) = v.strip_prefix('"') {
            Value::Str(rest.strip_suffix('"').ok_or(ParseError::Unterminated(line))?.to_string())
        } else if v == "true" || v == "false" {
            Value::Bool(v == "true")
        } else {
            Value::Int(v.parse().map_err(|cause| ParseError::BadNumber { line, text: v.to_string(), cause })?)
        };
        out.last_mut().unwrap().1.insert(k.to_string(), value);
    }
    Ok(out)
}

#[derive(Debug)]
pub struct Config {
    pub name: String,
    pub port: i64,
    pub workers: i64,
    pub debug: bool,
}

fn int(sec: &Section, key: &'static str, min: i64, max: i64) -> std::result::Result<i64, ConfigError> {
    match sec.get(key) {
        Some(Value::Int(i)) if (min..=max).contains(i) => Ok(*i),
        Some(Value::Int(i)) => Err(ConfigError::OutOfRange { key, min, max, got: *i }),
        _ => Err(ConfigError::Missing(key)),
    }
}

pub fn load(text: &str) -> std::result::Result<Config, ConfigError> {
    let sections = parse(text)?;
    let mut cfg = Config { name: String::new(), port: 0, workers: 1, debug: false };
    for (name, sec) in &sections {
        match name.as_str() {
            "root" => {
                cfg.name = match sec.get("name") {
                    Some(Value::Str(s)) => s.clone(),
                    _ => return Err(ConfigError::Missing("name")),
                };
                cfg.debug = matches!(sec.get("debug"), Some(Value::Bool(true)));
            }
            "server" => {
                cfg.port = int(sec, "port", 1, 65535)?;
                cfg.workers = int(sec, "workers", 1, 64)?;
            }
            other => return Err(ConfigError::UnknownSection(other.to_string())),
        }
    }
    Ok(cfg)
}

fn fetch(id: u32) -> std::result::Result<String, HttpError> {
    match id % 4 {
        0 => Ok(format!("body-{id}")),
        1 => Err(HttpError { id, status: 503, source: Some(TransportError::Timeout(250 * id as u64)) }),
        2 => Err(HttpError { id, status: 502, source: Some(TransportError::Refused { host: format!("10.0.0.{id}") }) }),
        _ => Err(HttpError { id, status: 495, source: Some(TransportError::Tls("bad certificate".into())) }),
    }
}

fn authorize(user: &str, action: &str) -> std::result::Result<(), ServiceError> {
    if user.starts_with("admin") || action == "read" {
        Ok(())
    } else if user == "bot" {
        Err(ServiceError::RateLimited { retry_in: 30 })
    } else {
        Err(ServiceError::Forbidden { user: user.into(), action: action.into() })
    }
}

fn handle(user: &str, action: &str, id: u32, config: &str) -> std::result::Result<String, ServiceError> {
    authorize(user, action)?;
    let cfg = load(config)?;
    if cfg.workers > 32 {
        return Err(ServiceError::Internal(format!("{} workers", cfg.workers)));
    }
    let body = fetch(id)?;
    Ok(format!("{}:{} {}", cfg.name, cfg.port, body))
}

fn validate(name: &str, age: u32, email: &str) -> std::result::Result<(), Vec<ValidationError>> {
    let mut errs = vec![];
    if name.is_empty() {
        errs.push(ValidationError::EmptyName);
    } else if name.len() > 8 {
        errs.push(ValidationError::NameTooLong(name.into(), 8));
    }
    if !(1..130).contains(&age) {
        errs.push(ValidationError::Age(age));
    }
    if !email.contains('@') {
        errs.push(ValidationError::Email(email.into()));
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

fn app_step(i: u32) -> Result<u32> {
    ensure!(i != 7, "step {i} is reserved");
    if i == 11 {
        bail!("step {} gave up", i);
    }
    let text = fetch(i * 4).with_context(|| format!("fetching for step {i}"))?;
    let n: u32 = text.trim_start_matches("body-").parse().context("parsing the body")?;
    Ok(n + i)
}

fn app_run(config: &str) -> Result<i64> {
    let cfg = load(config).context("loading the configuration")?;
    let mut total = cfg.port;
    for i in [1, 2, 3, 7, 11] {
        match app_step(i) {
            Ok(n) => total += n as i64,
            Err(e) => println!("  step error: {e:#}"),
        }
    }
    if cfg.debug {
        return Err(anyhow!("debug builds stop after {total}"));
    }
    Ok(total)
}

fn chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut parts = vec![e.to_string()];
    let mut cur = e.source();
    while let Some(s) = cur {
        parts.push(s.to_string());
        cur = s.source();
    }
    parts.join(" <- ")
}

const GOOD: &str = "name = \"api\"\ndebug = false\n[server]\nport = 8080\nworkers = 4\n";
const CONFIGS: [&str; 7] = [
    GOOD,
    "name = \"api\"\n[server]\nport = 70000\nworkers = 4\n",
    "name = \"api\"\n[server]\nport = 80\n",
    "debug = true\n",
    "name = \"api\"\n[server]\nport = eighty\n",
    "name = \"api\"\nthis line has no equals\n",
    "name = \"api\"\n[storage]\npath = \"/tmp\"\n",
];

fn main() {
    for (i, c) in CONFIGS.iter().enumerate() {
        match load(c) {
            Ok(cfg) => println!("config {i}: ok {} {} {} {}", cfg.name, cfg.port, cfg.workers, cfg.debug),
            Err(e) => println!("config {i}: {}", chain(&e)),
        }
    }
    let cases = [("admin", "write", 4), ("alice", "read", 5), ("bob", "write", 8), ("bot", "read", 6), ("bot", "write", 1), ("admin2", "read", 7)];
    for (user, action, id) in cases {
        match handle(user, action, id, GOOD) {
            Ok(s) => println!("handle {user} {action} {id}: {s}"),
            Err(e) => {
                let kind = match &e {
                    ServiceError::Config { .. } => "config",
                    ServiceError::Http { source } if source.status >= 500 => "http-5xx",
                    ServiceError::Http { .. } => "http",
                    ServiceError::Forbidden { .. } => "forbidden",
                    ServiceError::RateLimited { .. } => "rate-limited",
                    ServiceError::Internal(_) => "internal",
                };
                println!("handle {user} {action} {id}: [{kind}] {}", chain(&e));
            }
        }
    }
    for (n, a, e) in [("ada", 36, "ada@x.org"), ("", 0, "nobody"), ("bartholomew", 200, "b@x"), ("eve", 30, "eve")] {
        match validate(n, a, e) {
            Ok(()) => println!("valid {n:?}"),
            Err(errs) => println!("invalid {n:?}: {}", errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; ")),
        }
    }
    match app_run(GOOD) {
        Ok(t) => println!("app total {t}"),
        Err(e) => println!("app error {e:#}"),
    }
    let e = app_run("name = \"x\"\ndebug = true\n[server]\nport = 1\nworkers = 1\n").unwrap_err();
    println!("app error {e:#}");
    let e = app_run(CONFIGS[1]).unwrap_err();
    let down = e.downcast_ref::<ConfigError>().map(|c| matches!(c, ConfigError::OutOfRange { .. }));
    println!("downcast {:?}; chain {}", down, e.chain().count());
    let io: ConfigError = std::io::Error::new(std::io::ErrorKind::NotFound, "config.toml").into();
    println!("io {io} / {:?}", std::error::Error::source(&io).is_none());
    println!("done");
}
