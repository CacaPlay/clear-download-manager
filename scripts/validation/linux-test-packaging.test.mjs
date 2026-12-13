import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const config = (name) => JSON.parse(readFileSync(
  new URL(`../../src-tauri/${name}`, import.meta.url), "utf8"
));

test("Linux Test bundles only a Debian package under the isolated Test identity", () => {
  const stable = config("tauri.conf.json");
  const linux = config("tauri.linux-test.conf.json");
  assert.equal(linux.identifier, config("tauri.test.conf.json").identifier);
  assert.notEqual(linux.identifier, stable.identifier);
  assert.equal(linux.mainBinaryName, "clear-download-manager-test");
  assert.deepEqual(linux.bundle.targets, ["deb"]);
  assert.equal(linux.bundle.createUpdaterArtifacts, false);
  assert.equal(linux.plugins.updater, null);
  assert.deepEqual(linux.bundle.resources, ["resources/licenses/*"]);
  assert.ok(linux.bundle.linux.deb.depends.includes("xdg-utils"));
});
