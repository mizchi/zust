"""Shared module expansion and generated prelude inputs for the self-host bundles."""
import glob
import os
import re
import sys

# zustc does not expand macro_rules! in item position, so enc_struct! is expanded here
def expand_enc_struct(src):
    def ex(m):
        t, fs = m.group(1), [f.strip() for f in m.group(2).split(",") if f.strip()]
        e = "".join(f"        if !crate::enc::Enc::is_empty_val(&self.{f}) {{ mask |= bit; }} bit <<= 1;\n" for f in fs)
        w = "".join(f"        if mask & bit != 0 {{ crate::enc::Enc::enc(&self.{f}, out); }} bit <<= 1;\n" for f in fs)
        d = "".join(f"        if mask & bit != 0 {{ v.{f} = crate::enc::Enc::dec(r)?; }} bit <<= 1;\n" for f in fs)
        return (f"impl crate::enc::Enc for {t} {{\n    fn enc(&self, out: &mut Vec<u8>) {{\n        let mut mask: u64 = 0;\n        let mut bit = 1u64;\n{e}        let _ = bit;\n"
                f"        crate::enc::put_varint(out, mask);\n        let mut bit = 1u64;\n{w}        let _ = bit;\n    }}\n"
                f"    fn dec(r: &mut crate::enc::Rd) -> Option<Self> {{\n        let mask = r.varint()?;\n        let mut v = {t}::default();\n        let mut bit = 1u64;\n{d}        let _ = bit;\n        Some(v)\n    }}\n}}\n")
    return re.sub(r"crate::enc_struct!\((\w+) \{([^}]*)\}\);", ex, src)

# Scan only the tokens needed to follow inline module scopes. Braces and module
# declarations in comments and literals do not affect the scope.
MODULE_TOKEN = re.compile(
    r'//[^\n]*|(?P<comment>/\*)'
    r'|[bc]?r(?P<hashes>\#*)".*?"(?P=hashes)|"(?:\\.|[^"\\])*"'
    r"|b?'(?:\\(?:u\{[^}]*\}|x[0-9a-fA-F]{2}|.)|[^'\\\n])'"
    r'|(?P<module>(?<!\w)(?:#\s*\[\s*path\s*=\s*"(?P<path>[^"]+)"\s*\]\s*)?'
    r'(?P<vis>pub(?:\s*\([^)]+\))?\s+)?mod\s+(?P<name>(?:r#)?\w+)\s*(?P<end>[;{]))'
    r'|(?P<brace>[{}])',
    re.S,
)
BLOCK_COMMENT = re.compile(r'/\*|\*/')

def after_block_comment(source, pos):
    depth = 1
    for token in BLOCK_COMMENT.finditer(source, pos):
        depth += 1 if token.group() == "/*" else -1
        if depth == 0:
            return token.end()
    return len(source)

def inline_modules(source, file_path, mod_rs=None):
    """Inline external Rust modules using the current file and inline module directories."""
    here = os.path.dirname(file_path)
    if mod_rs is None:
        mod_rs = os.path.basename(file_path) in ("mod.rs", "lib.rs", "main.rs")
    children = here if mod_rs else os.path.splitext(file_path)[0]
    scopes = [None]
    parts = []
    pos = copied = 0
    while (token := MODULE_TOKEN.search(source, pos)) is not None:
        pos = token.end()
        if token["comment"]:
            pos = after_block_comment(source, pos)
        elif token["module"]:
            name, path = token["name"], token["path"]
            module_name = name.removeprefix("r#")
            directory = scopes[-1]
            if directory is None:
                directory = here if path else children
            if token["end"] == "{":
                scopes.append(os.path.join(directory, path or module_name))
                continue
            target = os.path.join(directory, path or (module_name + ".rs"))
            if not path and not os.path.isfile(target):
                target = os.path.join(directory, module_name, "mod.rs")
            if not os.path.isfile(target):
                sys.stderr.write(f"note: no file for mod {name}; in {file_path} (left as written)\n")
                continue
            with open(target) as module:
                contents = inline_modules(module.read(), target, True if path else None)
            parts.extend((source[copied:token.start()], f"{token['vis'] or ''}mod {name} {{\n{contents}\n}}"))
            copied = pos
        elif token["brace"] == "{":
            scopes.append(scopes[-1])
        elif token["brace"] == "}" and len(scopes) > 1:
            scopes.pop()
    parts.append(source[copied:])
    return "".join(parts)

def body(p):
    return inline_modules(open(p).read(), p)


def with_prelude(prelude, out_dir):
    target_dir = os.environ.get("CARGO_TARGET_DIR", "target")
    preludes = glob.glob(os.path.join(target_dir, "release/build/zust-syntax*/**/prelude_items.rs"), recursive=True)
    if not preludes:
        sys.exit(f"No generated prelude in {target_dir}/release. Build zustc in release mode first.")
    items = max(preludes, key=os.path.getmtime)
    prelude_source = os.path.relpath(os.path.join(os.path.dirname(items), "prelude_source.rs.in"), out_dir)

    # Resolve literal includes next to the original prelude, not the generated bundle.
    prelude = re.sub(r'include_str!\("([^"]+\.rs\.in)"\)',
                     lambda m: 'include_str!("' + os.path.relpath(os.path.join("crates/syntax/src", m[1]), out_dir) + '")',
                     prelude)

    prelude = (prelude
        .replace('include_str!(concat!(env!("OUT_DIR"), "/prelude_source.rs.in"))', f'include_str!("{prelude_source}")')
        .replace('include!(concat!(env!("OUT_DIR"), "/prelude_items.rs"));', open(items).read()))
    return prelude
