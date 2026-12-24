// @ts-ignore: no @types/node here
import assert from "node:assert/strict";
import { destructured, field, matched, or, variant } from "./nulls.js";
import type { E } from "./nulls_types.ts";
import { back_w, f64, fresh, in_city, label, nick, nick_w, read, rename, same, shape_w, tags, write, zip } from "./users.js";
import type { User } from "./model.js";

const bare: User = { id: 1, age: undefined };
const ana: User = { id: 2, nick: "ana", address: { city: "Oslo", zip: "0150" }, tags: ["a", "b"], age: 30 };
assert.deepEqual([bare, ana].map(nick), ["-", "ana"]);
assert.deepEqual([bare, ana, { ...ana, address: { city: "Bergen", zip: null } }].map(zip), ["nowhere", "0150", "Bergen"]);
const renamed: User = rename(ana, undefined);
assert.equal(renamed.nick, undefined);
assert.equal(renamed.address, ana.address);
assert.equal(rename(bare, "b").nick, "b");
assert.deepEqual(fresh(f64(3)), { id: 3, nick: undefined, address: { city: "x", zip: undefined }, tags: ["new"], age: undefined });
assert.equal(tags([bare, ana]), 2);
assert.deepEqual([same(bare, { id: 1, nick: undefined, age: undefined }), same(ana, { ...ana, tags: ["a", "b"] }), same(ana, renamed)], [true, true, false]);
assert.deepEqual([label({ kind: "circle", r: 2 }), label({ kind: "circle", r: 2, label: "l" }), label({ kind: "empty", why: undefined })], ["r2", "l", "empty"]);
assert.deepEqual(["Oslo", "Rome"].map((c) => in_city([bare, ana], c)), ["ana", "nobody"]);
assert.deepEqual(read('{"id":1}'), { TAG: "Ok", _0: { id: 1, nick: undefined, address: undefined, tags: undefined, age: undefined } });
assert.equal(write(bare), '{"id":1,"nick":null,"address":null,"tags":null,"age":null}');
assert.deepEqual([bare, ana].map(nick_w), ["-", "ana"]);
assert.ok(same(back_w(ana), ana) && same(back_w(bare), bare));
assert.deepEqual([shape_w({ kind: "circle", r: 2 }), shape_w({ kind: "empty", why: "w" })], [{ kind: "circle", r: 2, label: undefined }, { kind: "empty", why: "w" }]);
// @ts-expect-error: `null` is not one of model.ts's `nick`
nick({ id: 1, nick: null, age: 1 });
const z = { zip: null };
const at: E = { kind: "one", at: null };
assert.deepEqual([field(z), destructured(z), matched(z), variant(at), or(z)], [undefined, [undefined, undefined], undefined, undefined, "-"]);
assert.deepEqual([field({ zip: "1" }), destructured({ zip: "1", nick: "n" }), matched({ zip: "2" }), variant({ kind: "one", at: 0 })], ["1", ["1", "n"], "2", 0]);
console.log("ok");
