// (tests/mapper.rs: zustscript's types in TS, without a build)
import { shift, start, hello, add$i32, i32, f64 } from "./main.zsc";
import type { Pt } from "./lib/geo.zsc";

const p: Pt = shift(start(), f64(1));
export const line = `${hello({ name: "a", age: 3 })} ${p.x} ${add$i32(i32(1), i32(2))}`;
console.log(line);
