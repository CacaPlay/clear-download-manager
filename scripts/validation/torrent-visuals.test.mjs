import assert from 'node:assert/strict';
import test from 'node:test';
import { torrentActionIcon, torrentFileGlyphType, torrentPayloadGlyphType } from '../../app-ui/download-manager/view/torrent-visuals.js';
import { normalizeJobs } from '../../app-ui/download-manager/core/model.js';

test('Torrent glyphs use known local payload types, not the container or magnet URL', () => {
  for (const [path, kind] of [['album.MP3','audio'], ['Disk.iso','disk'], ['docs/a.pdf','pdf'], ['a.zip','archive'], ['a.exe','package'], ['folder/a.epub','ebook'], ['a.png','image'], ['x.torrent','generic']]) {
    assert.equal(torrentFileGlyphType(path), kind);
  }
  assert.equal(torrentPayloadGlyphType({title:'Linux 1.4', sourceUrl:'https://test.invalid/file.pdf'}), 'generic');
  assert.equal(torrentPayloadGlyphType({title:'Archive.zip'}), 'archive');
});

test('Selected files inform glyphs without guessing mixed or unknown payloads', () => {
  const files = [
    {path:'Disk.iso',bytes:1000,selected:true},
    {path:'Notes.pdf',bytes:5,selected:true}
  ];
  assert.equal(torrentPayloadGlyphType({},files), 'disk');
  assert.equal(torrentPayloadGlyphType({},[{...files[0],bytes:6},files[1]]), 'generic');
  assert.equal(torrentPayloadGlyphType({},[{...files[0],selected:false},files[1]]), 'pdf');
  assert.equal(torrentPayloadGlyphType({},[{...files[0],bytes:0},files[1]]), 'generic');
});

test('Recognized payload extensions preserve torrent queue routing', () => {
  const jobs = normalizeJobs({jobs:[
    {id:1, kind:'torrent', title:'Archive.zip'},
    {id:2, kind:'file', title:'Archive.zip'}
  ]});
  const torrent = jobs.find(job => job.id === 1);
  const regular = jobs.find(job => job.id === 2);
  assert.equal(torrent.kind, 'torrent');
  assert.equal(torrentPayloadGlyphType(torrent), 'archive');
  assert.equal(regular.kind, 'archive');
});

test('Action art is decorative, themed, and does not interpolate an unchecked name', () => {
  assert.match(torrentActionIcon('folder'), /aria-hidden="true"/);
  assert.match(torrentActionIcon('folder'), /stroke="currentColor"/);
  assert.doesNotMatch(torrentActionIcon('<script>'), /<script>/);
});
