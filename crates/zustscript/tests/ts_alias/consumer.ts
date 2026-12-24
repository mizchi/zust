// @ts-ignore: no @types/node here
import assert from "node:assert/strict";
import { all, area, called, f64, ids, loaded, names, next, next_w, nick, nick_w, picked, press, row_nick, row_of, shown, stepped, total_w, width } from "./app.js";
import type { Entry, Row } from "./app.js";
import { entry } from "./lib.js";
import type { Id, Label, OnPick, Props, Table, User } from "./model.js";

const ana: User = { id: 1, name: "ana", nick: "a", tags: ["x"] };
const bob: User = { id: 2, name: "bob", nick: null, tags: [] };
const us = [ana, bob];

// A name is the type it stands for: a plain `number` goes in and comes out
const id: Id = next(4);
assert.deepEqual([id, next_w(id), ids(us), total_w([1, 2, 3])], [5, 6, [1, 2], 6]);
assert.deepEqual(us.map(nick), ["a", "bob"]);
const l: Label = shown("s");
assert.deepEqual([l, shown(undefined), shown(), nick_w(ana), nick_w(bob)], ["s!", undefined, undefined, "a", undefined]);
// @ts-expect-error: a function of ours takes no `null`, though TS's `Nick` may be one
const _none = () => shown(null);
assert.equal(width([2, 5]), 3);

const log: unknown[] = [];
const on: OnPick = (id, tags) => { log.push(id, tags); };
picked({ id: 7, on });
const e: Entry = entry(8, on);
picked(e);
const row = { id: 3, label: undefined, nick: null, on, steps: [(n: number) => n * 2, (n: number) => n + 1], span: [0, 1] as [number, number], users: us };
const props: Props = { row, onPick: on, step: (n) => n * 10, pair: [9, "p"] };
assert.equal(press(props), 61);
assert.deepEqual(log.splice(0), [7, ["x"], 9, ["x"], 9, ["p"], 3, []]);
assert.equal(press({ ...props, row: { ...row, on: undefined, steps: [] } }), 30);
assert.deepEqual(log.splice(0), [9, ["p"]]);

// `Row`, which model.ts does not export, is the same type there and here
const mine: Row = row_of(props);
const back: Table["rows"] = [mine];
const theirs: Row = back[0];
assert.deepEqual([theirs.label, theirs.nick, theirs.on === on, row_nick(props), row_nick({ ...props, row: { ...row, nick: "n" } })], ["l", undefined, true, undefined, "n"]);

assert.deepEqual([area({ kind: "circle", r: 2 }), area({ kind: "empty" }), stepped((n) => n + 1, f64(0))], [12, 0, 2]);
assert.deepEqual(names(us, 2), ["bob", "n", "m", "-"]);
assert.deepEqual(names(us, 3)[0], "nobody");
assert.deepEqual([called(us, 1), called(us, 3)], [["ana", "ana"], [undefined, "no"]]);
assert.deepEqual([await loaded(us, 1), await loaded(us, 5)], ["ana", "nobody"]);
assert.equal(all([1, 2], on), true);
assert.deepEqual(log, [1, ["#1"], 2, ["#2"]]);
console.log("ok");
