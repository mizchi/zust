// Where stack traces say the code of a .zsc file is (tests/node.rs, tests/bundlers.mjs)
import { far, opt, pick } from "./trace/places.zsc";

for (const f of [() => pick([1, 2], 7), () => far([1, 2]), () => opt(4)] as (() => number)[]) {
  try {
    f();
  } catch (e) {
    console.log([...((e as Error).stack ?? "").matchAll(/places\.zsc:(\d+:\d+)/g)].map((m) => m[1]).join(" "));
  }
}
