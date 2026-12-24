// node driver.mjs <dir of the output>
import assert from "node:assert/strict";
const dir = process.argv[2];
const m = await import(`${dir}/todo.js`);
assert.deepEqual(Object.keys(m.bare()), ["id", "title", "seen"]);
const { on, ...full } = m.full();
assert.deepEqual(full, { id: 2, title: "full", note: "n", tags: ["a"], due: 3, kind: { TAG: "Work", _0: "w" }, at: { city: "Oslo", zip: "0150" }, twice: 4, seen: true });
assert.deepEqual([m.call(m.full()), m.call(m.bare())], [2, -1]);
const pick = (t) => [t.note, t.due, t.tags, t.twice];
assert.deepEqual(m.options("ab", full).map(pick), [["ab", 5, ["a"], undefined], ["ab", 2, ["a"], undefined], ["m", 1, ["a"], undefined]]);
assert.deepEqual(m.options("", m.bare()).map(pick), [[undefined, 5, undefined, undefined], [undefined, undefined, undefined, undefined], [undefined, 0, undefined, undefined]]);
assert.deepEqual([m.note(m.bare()), m.note(m.with_note(m.bare(), "x")), m.note({ id: 1, title: "t" })], ["-", "x", "-"]);
assert.deepEqual(m.same(), [true, false]);
assert.deepEqual([m.json(), m.place('{"city":"Rome"}')._0.zip, m.place('{"city":"Rome","zip":"1"}')._0.zip], ['{"city":"Rome","zip":null}', undefined, "1"]);
assert.deepEqual(m.boxes(), [1, 2]);
assert.deepEqual([m.user(1), m.named(2)], [{ id: 1, name: "u" }, { id: 2, name: "u", nick: "n", team: "red" }]);
for (const d of [dir, `${dir}/js`]) {
  const w = await import(`${d}/wasm.js`);
  assert.deepEqual([...w.sizes(4)], [10, 6, 4, 4], d);
  assert.deepEqual([...w.sizes(1)], [10, 9, 1, 10], d);
  assert.deepEqual([w.named("l").label, w.named("l").from], ["l", undefined], d);
  const r = w.renamed({ from: 3, name: "n" }, "s");
  assert.deepEqual([r.from, r.to, r.name, r.label], [3, 7, "n", "s"], d);
}
