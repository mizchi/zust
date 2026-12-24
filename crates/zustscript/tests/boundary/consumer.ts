import { asks, both, call, find, i32, keep$f64, f64, load, or_zero, positive } from "./users.js";
import type { User } from "./users.js";

const users: User[] = [{ id: i32(1), nick: undefined }, { id: i32(2) }];
const u = find(users);
if (u) {
  const id: number = u.id;
  console.log(id);
}
// @ts-expect-error: it may be undefined
console.log(find(users, i32(2)).id);
const n: number = positive(i32(1)) ?? 0;
const s: string = (await load(true)) ?? "";
both(undefined, i32(1));
// @ts-expect-error: only the last arguments can be left out
both(i32(1));
call();
call((x) => x);
or_zero();
const k: f64 | undefined = keep$f64(f64(1));
const g = asks("q");
const r = g.next();
if (r.done) {
  const v: number | undefined = r.value;
  console.log(v);
}
// @ts-expect-error: `None` is `undefined`
or_zero({ TAG: "None" });
const nick: string | undefined = users[0].nick;
console.log(n, s, k, nick);
