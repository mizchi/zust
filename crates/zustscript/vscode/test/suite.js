// Runs inside VS Code
const assert = require("node:assert/strict");
const { join } = require("node:path");
const { commands, extensions, languages, window, workspace, CompletionItemKind, ConfigurationTarget, Uri } = require("vscode");

/// Asks until the answer is `ok`: the server starts, and checks, in the background
async function until(what, ask, ok) {
  let last;
  for (const end = Date.now() + 20_000; Date.now() < end; await new Promise((r) => setTimeout(r, 50))) {
    last = await ask();
    if (ok(last)) return last;
  }
  assert.fail(`${what}: ${JSON.stringify(last)}`);
}

exports.run = async () => {
  const settings = workspace.getConfiguration("zustscript");
  const use = async (path) => {
    await settings.update("zscPath", path, ConfigurationTarget.Global);
    await commands.executeCommand("zustscript.restart");
  };
  const uri = Uri.file(join(process.env.DIR, "main.zsc"));
  const errors = () => languages.getDiagnostics(uri).map((d) => `${d.range.start.line + 1}: ${d.message}`);

  // (a zsc that is not there: the extension says so, and starts one that is after the setting changes)
  await settings.update("zscPath", join(process.env.DIR, "no-zsc"), ConfigurationTarget.Global);
  const doc = await workspace.openTextDocument(uri);
  const editor = await window.showTextDocument(doc);
  assert.equal(doc.languageId, "zustscript");
  await until("active", () => extensions.getExtension("local.zustscript").isActive, (a) => a);
  await use(process.env.ZSC);

  const at = (s, k = 0) => doc.positionAt(doc.getText().indexOf(s) + k);
  const hover = await until("hover", () => commands.executeCommand("vscode.executeHoverProvider", uri, at("norm(p)")), (h) => h.length > 0);
  assert.equal(hover[0].contents[0].value, "```zustscript\n// The distance from the origin\nexport fn norm(p: Point) -> f64\n```");
  const [def] = await commands.executeCommand("vscode.executeDefinitionProvider", uri, at("norm(p)"));
  assert.deepEqual([(def.targetUri ?? def.uri).path.split("/").pop(), (def.targetRange ?? def.range).start.line], ["lib.zsc", 3]);
  assert.deepEqual(errors(), []);

  await editor.edit((e) => e.insert(at("\n  norm"), "p."));
  const got = await commands.executeCommand("vscode.executeCompletionItemProvider", uri, at("p.\n", 2), ".");
  assert.deepEqual(got.items.filter((i) => i.kind !== CompletionItemKind.Text).map((i) => i.label.label ?? i.label), ["x", "y"]);
  await until("a syntax error", errors, (e) => e.length === 1);
  await editor.edit((e) => e.insert(at("p.\n", 2), "x + true;"));
  await until("a type error", errors, (e) => e.length === 1 && e[0].startsWith("5: type mismatch"));

  // (two at once leave one server: each would answer a hover)
  await Promise.all([1, 2].map(() => commands.executeCommand("zustscript.restart")));
  const hovers = await until("hover", () => commands.executeCommand("vscode.executeHoverProvider", uri, at("norm(p)")), (h) => h.length > 0);
  assert.equal(hovers.length, 1);
  await until("the error after a restart", errors, (e) => e.length === 1 && e[0].startsWith("5: type mismatch"));
  await commands.executeCommand("workbench.action.files.revert");
};
