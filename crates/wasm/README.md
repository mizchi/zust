# zust-wasm

The wasm32-unknown-unknown backend.

- `compile` has the shape of the Cranelift backend: it reads the recorded instructions and returns one function's
  code (a wasm function body) with relocations. Caching, the fork-parallel compile, ICF and the object layout of
  `session/build.rs` work unchanged.
- `write_module` writes one wasm module from the functions and data that the build would have put in an ELF object.
  zustc compiles whole programs, so no wasm linker is needed.

The module documentation in `src/lib.rs` describes the memory model and what keeps a program inside its sandbox.

## Hosting float parsing

When `str::parse::<f64>()` or `str::parse::<f32>()` is linked into a module, the prelude can import both
of the following functions from `env`. Supply every import listed by `WebAssembly.Module.imports(module)`
when instantiating the module.

| Import | Wasm signature | Result |
| --- | --- | --- |
| `env.strtod` | `(i64, i64) -> f64` | The parsed number rounded to binary64 |
| `env.strtof` | `(i64, i64) -> f32` | The parsed number rounded to binary32 |

Both arguments are pointers into the module's exported `memory`. The first points to a NUL-terminated
string. The prelude checks Rust's float syntax and passes a null second argument when parsing a string.
For a nonzero second argument, store the address of the first unconsumed byte there as a little-endian,
eight-byte pointer. If no characters convert, return zero and store the original input address. The
backend passes both pointers to JavaScript as `BigInt`; access the current `memory.buffer` on each call
so memory growth is handled. The [Node test host](../../tests/wasm/run.mjs) shows how to read the input
and write the end pointer.

Depends on: minclif. Tests: `tests/wasm.rs`.
