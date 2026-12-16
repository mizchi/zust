import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const module = new WebAssembly.Module(readFileSync(process.argv[2]));
assert.deepEqual(WebAssembly.Module.imports(module), []);
const guest = new WebAssembly.Instance(module).exports;
const text = new TextEncoder().encode("héllö");
const pointer = guest.cabi_realloc(0, 0, 1, text.length);
assert.ok(pointer > 0);
new Uint8Array(guest.memory.buffer).set(text, pointer);
assert.equal(guest["string-length"](pointer, text.length), 7);
