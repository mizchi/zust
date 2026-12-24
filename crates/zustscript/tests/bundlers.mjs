// Builds tests/node with each bundler (tests/bundlers.rs runs this in a copy of it)
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import * as esbuild from "esbuild";
import { rolldown } from "rolldown";
import { build, createServer } from "vite";
import esbuildPlugin from "zustscript/esbuild";
import rolldownPlugin from "zustscript/rolldown";
import vitePlugin from "zustscript/vite";

const run = (f) => execFileSync("node", [f], { encoding: "utf8" });
const want = "6 px 42 14\n";

const es = { entryPoints: ["app.ts"], bundle: true, format: "esm", outfile: "es/app.js", logLevel: "silent", plugins: [esbuildPlugin()] };
const rd = async () => {
  const b = await rolldown({ input: "app.ts", platform: "node", plugins: [rolldownPlugin()] });
  await b.write({ dir: "rd" });
};
const vite = (more) => build({ configFile: false, logLevel: "warn", plugins: [vitePlugin()], ...more });
const warned = [];
await Promise.all([
  esbuild.build(es),
  rd(),
  vite({ build: { ssr: "app.ts", outDir: "ssr" } }),
  vite({ build: { outDir: "web", assetsInlineLimit: 0, rollupOptions: { input: "app.ts" } }, customLogger: { ...console, warnOnce: (m) => warned.push(m), hasWarned: false, clearScreen() {}, hasErrorLogged: () => false, info() {}, warn: (m) => warned.push(m) } }),
]);
for (const f of ["es/app.js", "rd/app.js", "ssr/app.js"]) {
  assert.equal(run(f), want, f);
}
// a stack trace of the bundle is in the .zsc files (a bundler keeps some places only: the lines)
await Promise.all([
  esbuild.build({ ...es, entryPoints: ["trace.ts"], outfile: "es/trace.js", sourcemap: true }),
  rolldown({ input: "trace.ts", platform: "node", plugins: [rolldownPlugin()] }).then((b) => b.write({ dir: "rd", sourcemap: true })),
  vite({ build: { ssr: "trace.ts", outDir: "ssr", emptyOutDir: false, sourcemap: true } }),
]);
for (const f of ["es/trace.js", "rd/trace.js", "ssr/trace.js"]) {
  const lines = execFileSync("node", ["--enable-source-maps", f], { encoding: "utf8" }).trimEnd().split("\n").map((l) => l.replace(/:\d+/g, ""));
  assert.deepEqual(lines, ["6", "9 9", "13 12"], f);
}

// (for a browser: the .wasm is a file, and nothing of Node is imported)
const web = readdirSync("web/assets");
assert.equal(web.map((f) => f.replace(/^.*\./, ".")).sort().join(" "), ".js .wasm");
assert.deepEqual(warned, []);
assert.doesNotMatch(readFileSync(`web/assets/${web.find((f) => f.endsWith(".js"))}`, "utf8"), /import\(/);

// the dev server: a .zsc file is compiled again when a type it took from a .ts file changes, and only shown when it is right
const s = await createServer({ configFile: false, logLevel: "silent", plugins: [vitePlugin()], server: { middlewareMode: true, ws: false }, appType: "custom", optimizeDeps: { noDiscovery: true } });
// (or the error, which Vite gives as a plain object)
const code = () => s.transformRequest("/lib/shapes.zsc").then((r) => r.code, (e) => e);
const until = async (ok, what) => {
  for (let k = 0; k < 100; k++) {
    const c = await code();
    if (ok(c)) {
      return c;
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  assert.fail(what);
};
assert.match(await code(), /\/unit\.ts"/);
// (a change before the watcher looks at the file is none)
const seen = () => Object.entries(s.watcher.getWatched()).some(([dir, names]) => dir === process.cwd() && names.includes("unit.ts"));
for (let k = 0; !seen(); k++) {
  assert.ok(k < 100, "the watcher does not start");
  await new Promise((r) => setTimeout(r, 100));
}
const unit = readFileSync("unit.ts", "utf8");
writeFileSync("unit.ts", unit.replace("name: string }", "name: string; extra: number }"));
const e = await until((c) => typeof c !== "string", "the error does not show");
assert.match(e.message, /missing field\(s\) `extra` of `Unit`/);
assert.ok(e.loc.file.endsWith("lib/shapes.zsc") && e.loc.line === 6, JSON.stringify(e.loc));
writeFileSync("unit.ts", unit);
await until((c) => typeof c === "string", "the error does not go");
await s.close();

// esbuild's error is at the place in the .zsc file
writeFileSync("lib/sum.zsc", "export fn sum(xs: Array<f64>) -> f64 { nope }\n");
const failed = await esbuild.build(es).then(() => assert.fail("built"), (e) => e.errors);
assert.ok(failed.some((e) => e.text.includes("unknown name `nope`") && e.location.file.endsWith("sum.zsc") && e.location.line === 1 && e.location.column === 39), JSON.stringify(failed));
console.log("ok");
process.exit(0);
