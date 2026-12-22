# zustscript for VS Code

Errors as you type, hover, go to definition, completion and highlighting for `.zsc` files. The answers are those of
`zsc lsp`; the extension only starts it. It is not published.

```sh
cargo install --path ..                          # zsc
npm ci && npm run package                        # zustscript-0.0.1.vsix
code --install-extension zustscript-0.0.1.vsix
```

- `zustscript.zscPath`: the `zsc` to run, when it is not in VS Code's `PATH`
- `zustscript.zustcPath`: the `zustc` that checks the Rust in a `wasm fn` (empty: `zsc` looks for it)
- **zustscript: Restart the language server**: after a change to these, or a new `zsc`

Both settings name programs to run, so a workspace cannot set them.

`npm test` runs the extension in a VS Code it downloads, with `../target/release/zsc` (or `ZSC`). Without a display:
`xvfb-run -a npm test`. `VSCODE` names a VS Code to use instead.
