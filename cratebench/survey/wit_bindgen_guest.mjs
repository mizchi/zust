import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const encode = new TextEncoder();
const text = encode.encode("héllö");
const transformed = encode.encode("héllö!");
const module = new WebAssembly.Module(readFileSync(process.argv[2]));
const imports = WebAssembly.Module.imports(module);
imports.sort((left, right) => left.name.localeCompare(right.name));
assert.deepEqual(imports, [
    { module: "$root", name: "measure", kind: "function" },
    { module: "$root", name: "transform", kind: "function" },
]);
const instance = new WebAssembly.Instance(module, {
    $root: {
        measure(pointer, length) {
            assert.equal(typeof pointer, "number");
            assert.equal(length, text.length);
            const value = new Uint8Array(guest.memory.buffer, pointer, length);
            assert.deepEqual(value, text);
            return length;
        },
        transform(pointer, length, result) {
            assert.deepEqual(new Uint8Array(guest.memory.buffer, pointer, length), text);
            const output = writeText(transformed);
            const pair = new DataView(guest.memory.buffer, result, 8);
            pair.setUint32(0, output, true);
            pair.setUint32(4, transformed.length, true);
        },
    },
});
const guest = instance.exports;
function allocate(alignment, length) {
    const pointer = guest.cabi_realloc(0, 0, alignment, length);
    assert.ok(pointer > 0);
    return pointer;
}

function writeText(bytes = text) {
    const pointer = allocate(1, bytes.length);
    new Uint8Array(guest.memory.buffer).set(bytes, pointer);
    return pointer;
}

function assertString(result, expected) {
    const pair = new DataView(guest.memory.buffer, result, 8);
    const pointer = pair.getUint32(0, true);
    const length = pair.getUint32(4, true);
    assert.equal(length, expected.length);
    assert.deepEqual(new Uint8Array(guest.memory.buffer, pointer, length), expected);
}

assert.equal(guest["string-length"](writeText(), text.length), 7);
assert.equal(guest["host-string-length"](), 7);
const echo = guest.echo(writeText(), text.length);
assertString(echo, text);
guest.cabi_post_echo(echo);

const hostEcho = guest["host-echo"](writeText(), text.length);
assertString(hostEcho, transformed);
guest["cabi_post_host-echo"](hostEcho);

const numbers = [3, 0x0001f80a, 0xffffffff];
const input = allocate(4, 4 * numbers.length);
const entries = new DataView(guest.memory.buffer, input, 4 * numbers.length);
numbers.forEach((number, i) => entries.setUint32(4 * i, number, true));
const list = guest["list-copy"](input, numbers.length);
const descriptor = new DataView(guest.memory.buffer, list, 8);
assert.equal(descriptor.getUint32(4, true), numbers.length);
const copied = new DataView(guest.memory.buffer, descriptor.getUint32(0, true), 4 * numbers.length);
assert.deepEqual(numbers.map((_, i) => copied.getUint32(4 * i, true)), numbers);
guest["cabi_post_list-copy"](list);

const tuple = guest.fields(7, writeText(), text.length);
assert.equal(new DataView(guest.memory.buffer, tuple, 4).getUint32(0, true), 7);
assertString(tuple + 4, text);
guest.cabi_post_fields(tuple);
