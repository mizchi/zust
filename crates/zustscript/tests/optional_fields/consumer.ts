// TS leaves out what zustscript does (checked with tsc --strict)
import { List, note, with_note, i32, type Place, type Todo } from "./todo.js";
const p: Place = { city: "a" };
const t: Todo = { id: i32(1), title: "t", at: p };
const s: string = note(with_note(t, "x"));
const n: string | undefined = t.note;
// @ts-expect-error: a string, not a number
const bad: Place = { city: "a", zip: 1 };
export { s, n, bad, List };
