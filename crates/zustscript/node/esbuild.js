// import zustscript from "zustscript/esbuild": .zsc files in esbuild
import { dirname } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { compileAsync, inline, runtime, source, withMap } from "./compile.js";

/** `args`: more options for zsc, as `["--jsx-runtime", "hono/jsx/jsx-runtime"]` */
export default function zustscript({ args = [] } = {}) {
  return {
    name: "zustscript",
    setup(build) {
      build.onResolve({ filter: /^\.\/zsc-runtime\.js$/ }, ({ importer }) => (importer.endsWith(".zsc") ? { path: "zsc-runtime.js", namespace: "zsc", sideEffects: false } : undefined));
      build.onLoad({ filter: /.*/, namespace: "zsc" }, () => ({ contents: runtime(), loader: "js" }));
      build.onResolve({ filter: /^\.\.?\/.*\.js$/ }, ({ path, importer, namespace }) => {
        const url = namespace === "file" && importer && source(path, pathToFileURL(importer).href);
        return url ? { path: fileURLToPath(url) } : undefined;
      });
      build.onLoad({ filter: /\.zsc$/ }, async ({ path }) => {
        try {
          const { js, map, deps } = await compileAsync(path, inline, args);
          return { contents: withMap(js, map), loader: "js", resolveDir: dirname(path), watchFiles: deps };
        } catch (e) {
          const text = e.said || e.message;
          return { errors: [{ text, location: e.loc ?? { file: path } }], watchFiles: e.deps };
        }
      });
    },
  };
}
