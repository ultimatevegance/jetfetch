// Run `npm ci --prefix site` first. Desktop users only need the vendored SVGs.
import assert from "node:assert/strict";
import {mkdirSync, readFileSync, readdirSync, writeFileSync} from "node:fs";

const root = new URL("../", import.meta.url);
const source = new URL("site/node_modules/@phosphor-icons/core/", root);
const dest = new URL("assets/phosphor/", root);
const check = process.argv.includes("--check");
const read = path => readFileSync(path, "utf8").replaceAll("\r\n", "\n");
function sync(file, content) {
  if (check) assert.equal(read(file), content, file.pathname);
  else writeFileSync(file, content);
}
const registry = read(new URL("src/ui/icons.rs", root));
const files = [...registry.matchAll(/=> "([a-z-]+-(duotone|bold|fill))"/g)];
assert.ok(files.length);
if (!check) mkdirSync(dest, { recursive: true });
for (const [, name, weight] of files) {
  sync(new URL(name + ".svg", dest), read(new URL(`assets/${weight}/${name}.svg`, source)));
}
assert.deepEqual(readdirSync(dest).filter(f => f.endsWith(".svg")).sort(),
  files.map(([, name]) => name + ".svg").sort());
sync(new URL("packaging/PHOSPHOR.txt", root), read(new URL("LICENSE", source)));
console.log(`Verified ${files.length} Phosphor icons and their license.`);
