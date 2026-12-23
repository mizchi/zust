// import zustscript from "zustscript/vite": .zsc files in Vite, Rollup and Rolldown
import { basename } from "node:path";
import { readFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";
import { compileAsync, inline, RUNTIME, runtime, source } from "./compile.js";

const RUNTIME_ID = "\0zsc-runtime";
const path = (id) => id?.replace(/[?#].*$/, "");

/** `args`: more options for zsc, as `["--jsx-runtime", "hono/jsx/jsx-runtime"]` */
export default function zustscript({ args = [] } = {}) {
  let serve = false;
  // (each file a .zsc file was compiled with, and those .zsc files)
  const users = new Map();
  const read = (plugin, id, deps = []) => {
    users.forEach((ids) => ids.delete(id));
    for (const f of deps) {
      plugin.addWatchFile(f);
      users.set(f, (users.get(f) ?? new Set()).add(id));
    }
  };
  return {
    name: "zustscript",
    enforce: "pre",
    // (Vite's)
    configResolved(config) {
      serve = config.command === "serve";
    },
    // (Vite compiles only the changed file again; a .zsc file that took a type from it is another file now too)
    hotUpdate({ file, modules }) {
      const more = [...(users.get(file) ?? [])].flatMap((id) => [...(this.environment.moduleGraph.getModulesByFile(path(id)) ?? [])]);
      return more.length > 0 ? [...new Set([...modules, ...more])] : undefined;
    },
    resolveId(spec, importer) {
      const from = path(importer);
      if (!from || from.startsWith("\0")) {
        return null;
      }
      if (spec === RUNTIME && from.endsWith(".zsc")) {
        return RUNTIME_ID;
      }
      const url = source(spec, pathToFileURL(from).href);
      return url ? this.resolve(fileURLToPath(url), importer, { skipSelf: true }) : null;
    },
    async load(id) {
      if (id === RUNTIME_ID) {
        return { code: runtime(), map: null, moduleSideEffects: false };
      }
      const file = path(id);
      // (`x.zsc?raw` and `?url` are Vite's)
      if (!file.endsWith(".zsc") || /[?&](raw|url)\b/.test(id)) {
        return null;
      }
      // (a build writes the .wasm next to the JS; Vite writes no assets for a server)
      const inside = serve || this.environment?.config?.consumer === "server";
      const asset = (wasm) => `import.meta.ROLLUP_FILE_URL_${this.emitFile({ type: "asset", name: basename(wasm), source: readFileSync(wasm) })}`;
      try {
        const { js, deps } = await compileAsync(file, inside ? inline : asset, args);
        read(this, id, deps);
        return { code: js, map: null };
      } catch (e) {
        read(this, id, e.deps);
        this.error({ message: e.message, id: file, loc: e.loc });
      }
    },
  };
}
