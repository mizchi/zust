import { grouped, matched, pair, renamed, stats, i32 } from "./main.js";
import type { Stats, Todo } from "./main.js";
import { count, label } from "./shapes.js";

const c = count([true, false]);
const s: string = label(c);
// (to TS the two are one shape)
const t: Stats = c;
const again: string = label(stats([true]));
const todo: Todo = renamed({ id: i32(1), title: "a" }, "b");
const n: number = grouped([i32(1)])[0]!.double + pair().b.x + matched(i32(1)).x;
// @ts-expect-error: a field that is not there
c.count;
// @ts-expect-error: read only
c.done = i32(1);
export { s, t, again, todo, n };
