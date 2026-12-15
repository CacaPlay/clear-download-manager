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

test("Linux CDM windows can subscribe and unsubscribe from native events without emit privileges", () => {
  const stable = config("tauri.conf.json");
  const windows = config("capabilities/main-capability.json");
  assert.deepEqual(windows.platforms, ["windows"]);
  assert.ok(stable.app.security.capabilities.includes("linux-event-listeners"));
  const linux = config("capabilities/linux-event-listeners.json");
  assert.equal(linux.identifier, "linux-event-listeners");
  assert.deepEqual(linux.platforms, ["linux"]);
  assert.equal(linux.local, true);
  assert.equal(linux.remote, undefined);
  assert.deepEqual(linux.windows, ["main", "player", "media-prep", "playlist-prep", "http-prep"]);
  assert.deepEqual(linux.permissions.sort(), ["core:event:allow-listen", "core:event:allow-unlisten"]);
});

test("the native torrent file picker runs off the UI thread", () => {
  const source = readFileSync(new URL("../../src-tauri/src/commands/torrents.rs", import.meta.url), "utf8");
  const filePicker = source.split("#[tauri::command]")[1];
  assert.match(filePicker, /async fn choose_torrent_file\b/);
  assert.match(filePicker, /spawn_blocking\(move \|\| \{\s*crate::torrents::choose_torrent_file/);
});

test("only the native Linux beta shows the localized beta feedback notice", async () => {
  const { linuxBetaNoticeMarkup, showProgressDiagnostic } =
    await import("../../app-ui/modules/composition/linux-beta-notice.js");
  assert.equal(linuxBetaNoticeMarkup({ diagnostic: true }, "en"), "");
  assert.equal(linuxBetaNoticeMarkup({ linux_beta: false }, "es"), "");
  const beta = { linux_beta: true, diagnostic: true };
  assert.match(linuxBetaNoticeMarkup(beta, "en"), /Linux beta.*Report a problem/s);
  assert.match(linuxBetaNoticeMarkup(beta, "es"), /Linux beta.*Reportar un problema/s);
  assert.match(linuxBetaNoticeMarkup(beta, "en"), /Discord.*CacaPlay.*Copy/s);
  assert.equal(showProgressDiagnostic(beta), false);
  assert.equal(showProgressDiagnostic({ diagnostic: true }), true);
  assert.equal(showProgressDiagnostic({ diagnostic: false }), false);
});
