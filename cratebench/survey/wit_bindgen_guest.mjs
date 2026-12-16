import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = new TextEncoder().encode("héllö");
const module = new WebAssembly.Module(readFileSync(process.argv[2]));
assert.deepEqual(WebAssembly.Module.imports(module), [
    { module: "$root", name: "measure", kind: "function" },
]);
const instance = new WebAssembly.Instance(module, {
    $root: {
        measure(pointer, length) {
            assert.equal(typeof pointer, "number");
            assert.equal(length, text.length);
            const value = new Uint8Array(instance.exports.memory.buffer, pointer, length);
            assert.deepEqual(value, text);
            return length;
        },
    },
});
const guest = instance.exports;
function writeText() {
    const pointer = guest.cabi_realloc(0, 0, 1, text.length);
    assert.ok(pointer > 0);
    new Uint8Array(guest.memory.buffer).set(text, pointer);
    return pointer;
}
assert.equal(guest["string-length"](writeText(), text.length), 7);
assert.equal(guest["host-string-length"](), 7);
const result = guest.echo(writeText(), text.length);
const pair = new DataView(guest.memory.buffer, result, 8);
const pointer = pair.getUint32(0, true);
const length = pair.getUint32(4, true);
assert.equal(length, text.length);
assert.deepEqual(new Uint8Array(guest.memory.buffer, pointer, length), text);
guest.cabi_post_echo(result);
