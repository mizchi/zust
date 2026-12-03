"""The syntax modules used by both standalone AST self-host drivers."""

from pathlib import Path


def ast_modules():
    syntax = Path("crates/syntax/src")
    base = Path("crates/base/src")
    syntax_names = ("types", "parse", "ast_types", "ast_closure", "ast_summary", "regions", "wf", "lexer", "macro_spans")
    modules = [syntax / f"{name}.rs" for name in syntax_names] + [base / "key.rs", base / "fxhash.rs"]
    # ast_types recognizes Vec::Drain using the name assigned by the prelude.
    # Embedding the declaration keeps these syntax-only drivers independent of Cargo's generated prelude tables.
    drain = next(line for line in (syntax / "prelude.rs").read_text().splitlines() if line.startswith("pub const STD_VEC_DRAIN:"))
    sources = [f"mod {p.stem} {{\n{p.read_text()}\n}}" for p in modules]
    sources.append(f"mod prelude {{\n{drain}\n}}")
    return "\n".join(sources)
