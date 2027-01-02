import { test } from 'node:test';
import assert from 'node:assert/strict';
import { DEFAULT_DOWNLOAD_MANAGER_PREFERENCES, DOWNLOAD_MANAGER_STORAGE_KEY, LEGACY_DOWNLOAD_MANAGER_STORAGE_KEY } from '../../app-ui/download-manager/core/constants.js';
import { loadDownloadManagerPreferences, saveDownloadManagerPreferences } from '../../app-ui/download-manager/core/model.js';

function storage(entries = {}) {
  const store = new Map(Object.entries(entries));
  globalThis.localStorage = { getItem: key => store.get(key) ?? null, setItem: (key, value) => store.set(key, value), removeItem: key => store.delete(key) };
}

test('new installs and migrations without a sidebar choice start expanded', () => {
  storage();
  assert.equal(DEFAULT_DOWNLOAD_MANAGER_PREFERENCES.sidebarCollapsed, false);
  assert.equal(loadDownloadManagerPreferences().sidebarCollapsed, false);
  storage({ [LEGACY_DOWNLOAD_MANAGER_STORAGE_KEY]: JSON.stringify({ theme: 'dark' }) });
  assert.equal(loadDownloadManagerPreferences().sidebarCollapsed, false);
});

test('a saved sidebar choice survives migration and reload', () => {
  for (const collapsed of [true, false]) {
    storage({ [DOWNLOAD_MANAGER_STORAGE_KEY]: JSON.stringify({ sidebarCollapsed: collapsed, appearanceRevision: 4 }) });
    assert.equal(loadDownloadManagerPreferences().sidebarCollapsed, collapsed);
    saveDownloadManagerPreferences({ ...loadDownloadManagerPreferences(), sidebarCollapsed: !collapsed });
    assert.equal(loadDownloadManagerPreferences().sidebarCollapsed, !collapsed);
    storage({ [LEGACY_DOWNLOAD_MANAGER_STORAGE_KEY]: JSON.stringify({ sidebarCollapsed: collapsed }) });
    assert.equal(loadDownloadManagerPreferences().sidebarCollapsed, collapsed);
  }
});
