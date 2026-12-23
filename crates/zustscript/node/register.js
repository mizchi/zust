// node --import zustscript/register app.ts
import { registerHooks } from "node:module";
import { fileURLToPath } from "node:url";
import { compile, RUNTIME, runtime, source } from "./compile.js";

// (not a file: `node --watch` would see it go when the program ends)
const RUNTIME_URL = "zsc:runtime";
const isZsc = (url) => url?.startsWith("file:") && new URL(url).pathname.endsWith(".zsc");

registerHooks({
  resolve(spec, context, next) {
    if (spec === RUNTIME && isZsc(context.parentURL)) {
      return { url: RUNTIME_URL, format: "module", shortCircuit: true };
    }
    return next(source(spec, context.parentURL) ?? spec, context);
  },
  load(url, context, next) {
    if (url === RUNTIME_URL) {
      return { format: "module", source: runtime(), shortCircuit: true };
    }
    if (!isZsc(url)) {
      return next(url, context);
    }
    return { format: "module", source: compile(fileURLToPath(url)), shortCircuit: true };
  },
});
