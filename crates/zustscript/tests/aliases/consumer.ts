// TS sees each alias by its name, and what it stands for
import { type Env, type Step, type Table, adder, counts, f64, handled, i32, inner, lookup, outer, picked, shown } from "./main.js";
import { type Handler, type Id, type OnPick, entry } from "./lib.js";

const on: OnPick = (id, name) => console.log(id + 1, name.length);
picked(on, [i32(1)]);
const env: Env = [["a", f64(1)]];
const found: f64 | undefined = lookup(env, "a");
const id: Id = i32(3);
const step: Step = adder(id);
const n: i32 = step(id)(id);
const h: Handler<Id> = (event) => `${event}`;
const s: string | undefined = handled(h, id);
const t: Table<i32> = counts(["a"]);
const [title, of]: readonly [string, Id] = entry({ id, title: "t", onPick: on });
shown({ on, all: [on], env, later: h });
const some: i32 | undefined = inner({ $some: true, _0: undefined });
const box: { readonly _0: undefined } | i32 | undefined = outer(some)[0];
// @ts-expect-error: `Some(None)` is a box
const flat: i32 | undefined = outer(some)[0];
// @ts-expect-error: a string is no Id
picked(on, ["1"]);
// @ts-expect-error: the parameters' types are the alias's
const bad: OnPick = (id: string) => {};
console.log(found, n, s, t, title, of, box, flat, bad);
