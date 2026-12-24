// TS code passes and narrows the values as its own discriminated unions (tests/examples.rs: enum_shapes)
import { area, grow, next, size, start, toggle, f64, i32, type Color, type Msg, type Shape } from "./shape.js";
import type { Event } from "./event.js";

const circle: Shape = { kind: "circle", r: f64(2) };
const s: Shape = grow(circle);
function name(s: Shape): string {
  switch (s.kind) {
    case "circle": return `r ${s.r}`;
    case "rect": return `${s.w} x ${s.h}`;
    case "empty": return "-";
    default: return s satisfies never;
  }
}
const c: Color = next("red");
const m: Msg = start(i32(1));
const x: number = m.TAG === "Move" ? m.x : 0;
const lamp = toggle({ type: "On" });
const e: Event = { type: "resize", width: 2, height: 1 };
// @ts-expect-error: the tag is "circle"
area({ kind: "Circle", r: f64(1) });
// @ts-expect-error: a rect has an h
area({ kind: "rect", w: f64(1) });
// @ts-expect-error: only a circle has an r
circle.kind === "rect" && circle.r;
// @ts-expect-error: a color is "red" or "green"
next("Red");
export { name, s, c, x, lamp, e, size };
