import test from 'node:test';
import assert from 'node:assert/strict';
import { floatingRowMenu } from '../../app-ui/download-manager/view/shared.js';
import { renewHttpDialog } from '../../app-ui/download-manager/view/dialogs.js';

test('only paused or failed HTTP transfers with progress expose link renewal', () => {
  const rowMenu = (job) => floatingRowMenu(job, 1, {left:10,top:10}, 'en');
  const paused = {id:1, engine:'http-range', status:'paused', downloadedBytes:12, title:'file'};
  assert.match(rowMenu(paused), /data-dm-open-http-renew/);
  assert.match(rowMenu({...paused, status:'failed'}), /data-dm-open-http-renew/);
  for (const choice of [{status:'running'}, {status:'completed'}, {engine:'yt-dlp'}, {downloadedBytes:0}]) {
    assert.doesNotMatch(rowMenu({...paused, ...choice}), /data-dm-open-http-renew/);
  }
});

test('renewal is a native form with localized validation and no echoed source link', () => {
  const markup = renewHttpDialog({id:25, title:'<b>File</b>', sourceUrl:'https://example.test/signed?secret=abc'}, 'en');
  assert.match(markup, /Verify and resume/);
  assert.match(markup, /type="url"/);
  assert.match(markup, /data-dm-http-renew-form="25"/);
  assert.doesNotMatch(markup, /secret=abc|<b>File<\/b>/);
});
