// @ts-ignore: no @types/node here
import assert from "node:assert/strict";
import { attempt, cell, code, count, doubled, emit, empty, ends, f64, grid, half, half_w, head, named, number, or, page, pages, same, saved, sizes, times, total, value, visit } from "./app.js";
import type { Cell, Entry, Numbers } from "./app.js";
import { entry, first, twice_half } from "./lib.js";
import type { Grid, Res, User, Users, Visit } from "./model.js";
import type { Page, Pair, Series } from "./page.js";

const ana: User = { id: 1, name: "ana" };
const us: Users = { items: [ana, { id: 2, name: "bob" }], next: { items: [] } };

// A page of plain numbers goes in and comes out: `Page<number>`, not `Page<f64>`
const nums: Page<number> = { items: [1, 2], first: null };
const two: Page<number> = doubled(nums);
const alias: Numbers = nums;
assert.deepEqual([two.items, same(alias, { items: [1, 2] }), same(nums, two), sizes(us)], [[2, 4], true, false, [2, 0]]);
const p: Page<string> = page(["a", "b"]);
assert.deepEqual([p.first, p.items, first(["c"]).first, empty<User>().items], ["a", ["a", "b"], "c", []]);
assert.deepEqual([head(p, "-"), head({ items: ["x"], first: null }, "-"), head(empty<string>(), "-"), head(us, ana)], ["a", "x", "-", ana]);
// @ts-expect-error: the parameter of `Page` is the same all over it
const _bad = () => head(p, 1);

const h: Res<number> = half(f64(3));
assert.deepEqual([h, half(f64(-1)), twice_half(f64(8)), value(h), value({ kind: "failed", error: "four" })], [{ kind: "ok", value: 1.5 }, { kind: "failed", error: "negative" }, { kind: "ok", value: 2 }, 1.5, 4]);
assert.deepEqual([saved({ kind: "ok", value: ana }), saved({ kind: "failed", error: "no" }), code({ kind: "failed", error: 7 }), code({ kind: "ok", value: "s" })], ["ana", "no", 7, 0]);

const back: Pair<string, number> = ends([1, "z"]);
const v: Visit<User> = (page, [from, to]) => page.items.slice(from, to);
assert.deepEqual([back, or(undefined, "d"), or<string>("e", "d"), visit(v, us)], [["z", 1], "d", "e", ["ana"]]);

const log: unknown[] = [];
const g: Grid = {
  cells: [{ value: 1, on: (x) => { log.push(x); }, range: [2, 3] }],
  state: { kind: "at", cell: { value: "s", on: () => {}, range: ["l", "r"], owner: { value: ana, on: () => {}, range: [ana, ana] } } },
  onKey: (k) => { log.push(k); },
  page: { items: [["p", 1], ["q", 2]] },
};
assert.deepEqual([grid(g), grid({ ...g, state: { kind: "refused", why: "w" } }), log.splice(0)], ["-rpq", "wpq", ["k", 3, "k", 3]]);
// `Cell`, which model.ts does not export, is the same type there and here
const c: Cell<number> | undefined = cell(g);
const again: Grid["cells"] = c ? [c] : [];
assert.equal(again[0], g.cells[0]);

// (`Entry` is the .zsc file's own type: its numbers keep their brand)
const e: Entry<f64> = entry(nums, (x) => { log.push(x); });
emit(e);
assert.deepEqual(log.splice(0), [1, 2]);
assert.deepEqual([pages([f64(1)]), attempt(() => f64(5)), attempt(() => { throw "bad"; }), number("2.5")], [{ items: [1], first: 9 }, 5, 3, 2.5]);
times(() => { log.push("t"); });
assert.deepEqual([log, await count(["a", "b"]), await count([])], [["t", "t"], 2, -1]);

const s: Series<number> = { name: "s", values: [1, 2, 3] };
assert.deepEqual([total(s), total({ ...s, peak: 10 }), named(s, "n"), half_w(f64(3)), half_w(f64(-3))], [6, 16, { name: "n", values: ["s"], peak: "p" }, { kind: "ok", value: 1.5 }, { kind: "failed", error: "negative" }]);
console.log("ok");
