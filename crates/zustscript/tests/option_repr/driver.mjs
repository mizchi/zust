// (the directory of the compiled lib.zsc and wasm.zsc)
import assert from "node:assert/strict";
import { pathToFileURL } from "node:url";
const at = (f) => import(pathToFileURL(`${process.argv[2]}/${f}`).href);
const m = await at("lib.js");
const none = { $some: true, _0: undefined }; // `Some(None)`, `Some(())`

assert.deepEqual(m.all(), [
  "1", "some none", "none", "some none", "3",
  "ssn", "sn", "4", "ssn", "true false true",
  "5 0 0",
  "3 1 -1", "12 9 0 -1",
  "true false true true false true false true false", "1,some none", "2 true",
  "1", "some none", "none", "some none", "none",
  "1", "some none", "some none", "some none",
  "some none", "8", "some none",
]);
assert.deepEqual(m.strings(), ["none", "js", "a,-,-", "undefined", "x"]);
assert.equal(await m.later(), "true js");
assert.deepEqual(m.json(), ['{"id":1,"nick":null}', "[1,null]"]);
for (const s of ['{"id":1}', '{"id":1,"nick":null}']) assert.deepEqual(m.parse(s), { TAG: "Ok", _0: { id: 1, nick: undefined } });
assert.equal(m.parse('{"id":1,"nick":"x"}')._0.nick, "x");
assert.equal(m.parse('{"id":1,"nick":3}').TAG, "Err");
assert.deepEqual(m.users(), [{ id: 1, nick: "a" }, { id: 2, nick: undefined }]);
assert.deepEqual([{ id: 1 }, { id: 1, nick: null }, { id: 1, nick: "q" }].map(m.nick), ["-", "-", "q"]);
assert.deepEqual(m.deep(), { oo: none, u: none, xs: [1, undefined] });
assert.deepEqual(m.enums(), [{ TAG: "A", _0: undefined, _1: 1 }, { TAG: "A", _0: 1, _1: 2 }, { TAG: "B" }]);
assert.equal(m.cb((x) => x * 3), 12);
assert.equal(m.cb(() => null) ?? "none", "none");
assert.deepEqual([[], [undefined], [null], [3]].map((xs) => m.nested(m.last(xs))), [-2, -1, -1, 3]);

for (const f of ["wasm.js", "js/wasm.js"]) {
  const w = await at(f);
  assert.deepEqual([undefined, null, none, 4].map((x) => w.step(x)), [undefined, undefined, none, 5], f);
  // (as slots: a field left out is `None`)
  const nums = [{ a: undefined, b: none, c: true }, { a: 0, b: 2.5, c: false }, { a: null, c: true }].map((x) => w.nums(x));
  assert.deepEqual(nums.map((x) => [x.a ?? undefined, x.b, x.c]), [[undefined, none, true], [0, 2.5, false], [undefined, undefined, true]], f);
  // (as bytes)
  assert.deepEqual(w.wrap("", { s: undefined }), ["", none, undefined, none], f);
  assert.deepEqual(w.wrap(undefined, { s: "t" }), [none, "t", undefined, none], f);
  const t = w.same({ s: "a", k: none, u: { a: 1, c: true } });
  assert.deepEqual([t.s, t.k, t.u.a, t.u.b, t.u.c], ["a", none, 1, undefined, true], f);
  assert.equal(w.same({}).u, undefined, f);
}
