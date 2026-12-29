# zust-analyzer

The LSP server (stdio). It supports initialize, didOpen / didChange (incremental sync: a change sends its range, or the full text) / didClose, shutdown / exit,
documentSymbol, workspace/symbol, definition, references, hover and completion.

- Each open document has its own `Session` with an in-memory cache. Every open and change runs `Session::check`
  and publishes diagnostics. Unchanged fns are skipped by their "checked" mark, so the response time follows the size
  of the change. The check also records the types it gives the expressions (`Session::record_types`), which hover
  and `zustc/typeAt` read before the index's guess. In a workspace, the crate check (`ws.rs`) records them too, by
  file, and sends them with the diagnostics; a document takes its table when the check read its current version. A
  generic fn's types in its parameters' names need an instance made for the table, so only the open documents' are
  (`Session::record_files`).
- Symbols, definitions and references come from zust-ide's index of the open documents and the workspace's `.rs`
  files, remembered by mtime and size. `ZUST_ANALYZER_MEM_MB` (default 4) is the budget of the workspace index's
  text, not a bound on all memory: files past it keep their definitions and names only, and are read again when a
  reference or hover needs them, into a cache of the same budget that keeps at least the last one read (larger
  than the budget or not). Open documents are kept whole, outside it.
- Closed workspace files beyond that budget can reuse their symbol indexes on the next start. The index
  includes names, type information and positions. The analyzer also caches module declarations and literal
  include paths for files of 64 KiB and larger. The analyzer checks the file contents, module, features
  and target configuration before reusing a symbol index. It keeps a slot per path for each kind of data under
  `$XDG_CACHE_HOME/zust/workspace-index` (by default `~/.cache/zust/workspace-index`).
  Open documents and their unsaved edits stay out of this cache. Set
  `ZUST_ANALYZER_NO_WORKSPACE_CACHE=1` to disable reads and writes. You can delete the directory at any time.

- When the build toolchain has `rust-src`, the analyzer includes definition indexes for `std`, `core` and
  `alloc`. Each index is used only after checking the installed source and its module path. A different
  sysroot, a missing index or a changed file uses the regular library indexer. Set
  `ZUST_ANALYZER_NO_LIBRARY_CACHE=1` to bypass both bundled and on-disk indexes.

Depends on: zust-core (without `build`), zust-ide, serde_json. Tests: `tests/lsp.rs`; the KPI's LSP session
(`bench/lsp_parity.py`).
