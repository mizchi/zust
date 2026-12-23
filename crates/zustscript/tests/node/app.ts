// TypeScript → zustscript → TypeScript, in one directory (tests/node.rs)
import { show, total } from "./lib/shapes.zsc";
import { squares, twice } from "./lib/kernel.zsc";

const sizes: number[] = [1, 2, 3];
console.log(show(total(sizes)), twice(21), squares(new Float32Array(sizes)));
