import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { check, compile, complete } from "../site/playground/compiler.mjs";
import { examples } from "../site/playground/examples.mjs";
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

assert.deepEqual(check(instance, examples.routes), []);
const routes = compile(instance, examples.routes);
assert.ok(routes.wasm, routes.diagnostic);
const output = { 1: "", 2: "" };
const decoder = new TextDecoder();
assert.equal(runModule(new WebAssembly.Module(routes.wasm), {
  write: (fd, bytes) => { output[fd] += decoder.decode(bytes); },
  diagnostics: (message) => { output[2] += message; },
}), 0);
assert.equal(output[1], "Harbor -> Market -> Station -> Park -> Museum (8 min)\nHarbor -> Observatory: no route\n");
assert.equal(output[2], "");

const invalid = "fn main() { let wrong: u32 = true; }";
const bad = compile(instance, invalid);
assert.match(bad.diagnostic, /^1:\d+: mismatched types/);
assert.equal(bad.wasm, undefined);

const [diagnostic] = check(instance, invalid);
assert.equal(diagnostic.line, 1);
assert.ok(diagnostic.column > 1);
assert.match(diagnostic.message, /mismatched types/);
assert.deepEqual(check(instance, "fn main() {}"), []);

const local = 'fn main() { let answer = 42; let _ = "🦀"; ans';
assert.ok(complete(instance, local, local.length).items.some((item) => item.label === "answer" && item.kind === "Variable"));
const member = "struct Counter; impl Counter { fn increment(&self) {} } fn main() { let c: Counter = Counter; c.inc";
assert.ok(complete(instance, member, member.length).items.some((item) => item.label === "increment" && item.kind === "Method"));
const vec = "fn main() { let v: Vec<u32> = Vec::new(); v.pu";
assert.ok(complete(instance, vec, vec.length).items.some((item) => item.label === "push" && item.kind === "Method"));
for (const [source, label, kind] of [
  ["use std::|;\nfn main() {}", "collections", "Module"],
  ["use std::coll|", "collections", "Module"],
  ["use std::collections::BinaryH|eap;", "BinaryHeap", "Struct"],
  ["use std::collections::{HashMap,\n    VecD|", "VecDeque", "Struct"],
  ["use std::{cmp::{Rev|}};", "Reverse", "Struct"],
  ["use std::cmp::Ordering::Le|", "Less", "Variant"],
  ["use std::collections::binary_heap::Pee|", "PeekMut", "Struct"],
  ["use std::io::Wri|", "Write", "Trait"],
  ["mod std { pub struct Local; }\nuse std::Loc|", "Local", "Struct"],
]) {
  const cursor = source.indexOf("|");
  const { items } = complete(instance, source.replace("|", ""), cursor);
  assert.ok(items.some((item) => item.label === label && item.kind === kind), source);
}
const collection = "use std::collections::";
assert.ok(!complete(instance, collection, collection.length).items.some((item) => item.label === "Reverse"));

assert.equal(runModule(new WebAssembly.Module(hello.wasm), {
  maxOutput: 1,
  write: (_, bytes) => { cappedBytes += bytes.length; },
  diagnostics: (message) => diagnostics.push(message),
}), 125);
assert.ok(cappedBytes <= 1);
assert.match(diagnostics.at(-1), /output limit/);
console.log("Playground compiler, live diagnostics, completion and runtime passed");
