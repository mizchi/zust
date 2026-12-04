import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { compile } from "../site/playground/compiler.mjs";
import { runModule } from "../site/playground/runtime.mjs";

const [file] = process.argv.slice(2);
const { instance } = await WebAssembly.instantiate(readFileSync(file), {});

const hello = compile(instance, 'fn main() { println!("Hello {}!", "Wasm"); }');
assert.ok(hello.wasm, hello.diagnostic);
let stdout = "";
const diagnostics = [];
let cappedBytes = 0;
assert.equal(runModule(new WebAssembly.Module(hello.wasm), {
  write(fd, bytes) {
    assert.equal(fd, 1);
    stdout += new TextDecoder().decode(bytes);
  },
  diagnostics: (message) => diagnostics.push(message),
}), 0);
assert.equal(stdout, "Hello Wasm!\n");
assert.deepEqual(diagnostics, []);

const bad = compile(instance, "fn main() { let wrong: u32 = true; }");
assert.match(bad.diagnostic, /^1:\d+: mismatched types/);
assert.equal(bad.wasm, undefined);

assert.equal(runModule(new WebAssembly.Module(hello.wasm), {
  maxOutput: 1,
  write: (_, bytes) => { cappedBytes += bytes.length; },
  diagnostics: (message) => diagnostics.push(message),
}), 125);
assert.ok(cappedBytes <= 1);
assert.match(diagnostics.at(-1), /output limit/);
console.log("Playground compiler, diagnostics and runtime passed");
