// Compiles a .zsc file for a loader: its JS stands in the file's own place, so what it imports is found from there.
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

/** The module of helpers the JS of every .zsc file imports (one for the program) */
export const RUNTIME = "./zsc-runtime.js";

let shared;

const output = () => mkdtempSync(join(tmpdir(), "zsc-"));
const remove = (out) => rmSync(out, { recursive: true, force: true });
const zsc = () => process.env.ZSC || "zsc";
const args = (file, out, more) => [file, "-o", out, "--no-native-exports", "--deps", "--source-map", ...more];

/**
 * What zsc made: `js`, its source map `map` (with the file's name as the source, relative to the file), and `deps` (the
 * files it read). Throws zsc's errors. `url`: the JS expression for the URL of a
 * .wasm file, which it reads (what zsc wrote is removed then)
 */
function result(file, out, r, url) {
  if (r.error) {
    throw new Error(`${file}: running ${zsc()}: ${r.error.message} (put zsc on PATH, or set ZSC)`);
  }
  const deps = r.stdout.split("\n").filter((l) => l);
  // (`zsc: a.zsc → a.js` is for a build)
  const said = r.stderr.split("\n").filter((l) => r.status !== 0 || !l.startsWith("zsc: ")).join("\n").trimEnd();
  if (r.status !== 0) {
    const e = new SyntaxError(`${file} does not compile\n${said}`);
    const at = /^ {2}--> (.*):(\d+):(\d+)$/m.exec(said);
    // (as the bundlers show it; the column from 0)
    throw Object.assign(e, { deps, said, loc: at ? { file: at[1], line: Number(at[2]), column: Number(at[3]) - 1 } : undefined });
  }
  if (said) {
    process.stderr.write(`${said}\n`);
  }
  shared ??= readFileSync(join(out, RUNTIME), "utf8");
  const at = join(out, `${basename(file, ".zsc")}.js`);
  // (where the map is in a build: each loader takes it its own way)
  const js = readFileSync(at, "utf8").replace(/\/\/# sourceMappingURL=.*\n$/, "");
  const map = existsSync(`${at}.map`) ? { ...JSON.parse(readFileSync(`${at}.map`, "utf8")), sources: [basename(file)] } : null;
  return { js: js.replace(/new URL\("(\.\/[^"\n]*\.wasm)", import\.meta\.url\)/g, (_, f) => `new URL(${url(join(out, f))}, import.meta.url)`), map, deps };
}

/** JS with its map in it */
export const withMap = (js, map) => (map ? `${js}//# sourceMappingURL=data:application/json;base64,${Buffer.from(JSON.stringify(map)).toString("base64")}\n` : js);

/** The JS of the .zsc file at the path `file`, with its map in it */
export function compile(file) {
  const out = output();
  try {
    const { js, map } = result(file, out, spawnSync(zsc(), args(file, out, []), { encoding: "utf8", maxBuffer: Infinity }), inline);
    return withMap(js, map && { ...map, sources: [pathToFileURL(file).href] });
  } finally {
    remove(out);
  }
}

/** The same, while other files are compiled: `js`, `map` and `deps` */
export async function compileAsync(file, url, more = []) {
  const out = output();
  try {
    const r = await new Promise((done) => {
      const p = spawn(zsc(), args(file, out, more), { stdio: ["ignore", "pipe", "pipe"] });
      const r = { stdout: "", stderr: "" };
      for (const k of ["stdout", "stderr"]) {
        p[k].setEncoding("utf8").on("data", (t) => (r[k] += t));
      }
      p.on("error", (error) => done({ ...r, error })).on("close", (status) => done({ ...r, status }));
    });
    const { js, map, deps } = result(file, out, r, url);
    // (a bundle for browsers must not hold `node:fs`)
    return { js: js.replace('(await import("node:fs"))', 'process.getBuiltinModule("node:fs")'), map, deps };
  } finally {
    remove(out);
  }
}

/** The .wasm file in the JS itself */
export const inline = (wasm) => JSON.stringify(`data:application/wasm;base64,${readFileSync(wasm, "base64")}`);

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
