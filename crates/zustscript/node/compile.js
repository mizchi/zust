// Compiles a .zsc file for a loader: its JS stands in the file's own place, so what it imports is found from there.
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

/** The module of helpers the JS of every .zsc file imports (one for the program) */
export const RUNTIME = "./zsc-runtime.js";

let dir;
let count = 0;
let shared;

/** (the .wasm files are read when their module starts, which may be long after it was compiled) */
function output() {
  if (!dir) {
    dir = mkdtempSync(join(tmpdir(), "zsc-"));
    process.on("exit", () => rmSync(dir, { recursive: true, force: true }));
  }
  return dir;
}

/** The JS of a .zsc file. `file`: its path. Throws zsc's errors */
export function compile(file) {
  const zsc = process.env.ZSC || "zsc";
  const out = join(output(), `${count++}`);
  const r = spawnSync(zsc, [file, "-o", out, "--no-native-exports"], { encoding: "utf8" });
  if (r.error) {
    throw new Error(`${file}: running ${zsc}: ${r.error.message} (put zsc on PATH, or set ZSC)`);
  }
  // (`zsc: a.zsc → a.js` is for a build)
  const said = r.stderr.split("\n").filter((l) => r.status !== 0 || !l.startsWith("zsc: ")).join("\n").trimEnd();
  if (r.status !== 0) {
    throw new SyntaxError(`${file} does not compile\n${said}`);
  }
  if (said) {
    process.stderr.write(`${said}\n`);
  }
  shared ??= readFileSync(join(out, RUNTIME), "utf8");
  const js = readFileSync(join(out, `${basename(file, ".zsc")}.js`), "utf8");
  return js.replace(/new URL\("(\.\/[^"\n]*\.wasm)", import\.meta\.url\)/g, (_, f) => `new URL(${JSON.stringify(pathToFileURL(join(out, f)).href)})`);
}

/** The JS of the shared runtime. (A .zsc file was compiled before anything asks) */
export function runtime() {
  return shared;
}

/**
 * The file a relative import means, if it is not the one it names: the JS made of a .zsc file imports `./lib.js` for
 * `./lib.zsc`, and `./dom.js` may be written in TypeScript. `spec`: as written, in the file `parent` (URLs).
 */
export function source(spec, parent) {
  if (!/^\.\.?\/.*\.js$/.test(spec) || !parent?.startsWith("file:")) {
    return undefined;
  }
  const from = new URL(parent);
  const at = (ext) => new URL(spec.slice(0, -3) + ext, from);
  // (a .js next to its .zsc is what a build left there: the source is the newer)
  const order = from.pathname.endsWith(".zsc") ? [".zsc", ".js", ".ts", ".tsx"] : [".js", ".zsc"];
  const ext = order.find((ext) => existsSync(fileURLToPath(at(ext))));
  return ext && ext !== ".js" ? at(ext).href : undefined;
}
