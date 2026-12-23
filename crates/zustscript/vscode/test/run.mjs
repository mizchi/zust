// Starts VS Code with the extension and runs suite.js in it, on a copy of a small project
import { runTests } from "@vscode/test-electron";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const zsc = resolve(process.env.ZSC ?? join(root, "../target/release/zsc"));
if (!existsSync(zsc)) {
  console.error(`${zsc}: not found (cargo build --release in crates/zustscript, or set ZSC)`);
  process.exit(1);
}
const dir = mkdtempSync(join(tmpdir(), "zsc-vscode-"));
writeFileSync(join(dir, "lib.zsc"), "type Point = { x: f64, y: f64 }\n\n// The distance from the origin\nexport fn norm(p: Point) -> f64 { (p.x * p.x + p.y * p.y).sqrt() }\n");
writeFileSync(join(dir, "main.zsc"), 'import { norm, Point } from "./lib.zsc";\n\nexport fn main() -> f64 {\n  let p = Point { x: 3.0, y: 4.0 };\n  \n  norm(p)\n}\n');
try {
  await runTests({
    version: "1.151.1",
    vscodeExecutablePath: process.env.VSCODE,
    extensionDevelopmentPath: root,
    extensionTestsPath: join(root, "test/suite.js"),
    extensionTestsEnv: { ZSC: zsc, DIR: dir },
    launchArgs: [dir, "--no-sandbox", "--disable-gpu", "--disable-extensions", "--disable-workspace-trust", `--user-data-dir=${join(dir, ".user")}`],
  });
  console.log("vscode: ok");
} catch (e) {
  console.error(e);
  process.exitCode = 1;
} finally {
  rmSync(dir, { recursive: true, force: true, maxRetries: 5 });
}
