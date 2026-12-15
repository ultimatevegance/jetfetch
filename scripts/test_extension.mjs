import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import {createHash} from "node:crypto";
import {makeRequest, locale} from "../extension/common.js";

const file = path => readFileSync(new URL("../" + path, import.meta.url), "utf8");
const manifest = JSON.parse(file("extension/manifest.json"));
assert.equal(manifest.manifest_version, 3);
assert.equal(manifest.host_permissions, undefined);
const id = [...createHash("sha256").update(Buffer.from(manifest.key, "base64")).digest("hex").slice(0, 32)]
  .map(n => String.fromCharCode(97 + Number.parseInt(n, 16))).join("");
assert(file("src/bridge.rs").includes("chrome-extension://" + id + "/"));
const keys = lang => Object.keys(JSON.parse(file("extension/_locales/" + lang + "/messages.json"))).sort();
for (const lang of ["zh_TW","zh_CN"]) assert.deepEqual(keys(lang), keys("en"));
assert.equal(locale("zh-Hant-HK"),"zh_TW");
assert.equal(locale("zh_CN"),"zh_CN");
assert.equal(locale("de-DE"),"en");
const links = ["https://example.org/file","magnet:?xt=urn:btih:" + "a".repeat(40)];
assert.deepEqual(makeRequest("direct",links.join("\n")), {mode:"direct",links});
assert.deepEqual(makeRequest("video",links[0]), {mode:"video",url:links[0]});
for (const url of ["","file:///etc/hosts","javascript:alert(1)","https://user:password@example.org/","magnet:?xt=bad"]) {
  assert.throws(() => makeRequest("direct",url));
}
assert.throws(() => makeRequest("video",links.join("\n")));
console.log("Checked extension identity, locale keys and request validation", id);
