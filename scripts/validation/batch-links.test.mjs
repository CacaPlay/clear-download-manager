import assert from 'node:assert/strict';
import test from 'node:test';
import { reviewBatchLinks } from '../../app-ui/download-manager/batch-links.js';
import { batchLinksDialog } from '../../app-ui/download-manager/view/dialogs.js';

test('review preserves order, rejects non-HTTP and embedded credentials, and removes exact normalized duplicates', () => {
  assert.deepEqual(reviewBatchLinks([
    'https://example.com',
    'HTTPS://EXAMPLE.COM/',
    'https://example.com/?quality=60',
    'https://example.com/?quality=30',
    Object.assign(new URL('https://example.com'), { username: 'fixture-user', password: 'fixture-password' }).href,
    'http:example.com',
    'file:///tmp/video.mp4',
    'magnet:?xt=urn:btih:abc'
  ].join('\n')), { links: ['https://example.com', 'https://example.com/?quality=60', 'https://example.com/?quality=30'], invalid: 4, duplicates: 1, skipped: 0 });
});

test('review limits the number of entries and escapes input before rendering', () => {
  const result = reviewBatchLinks(Array.from({ length: 51 }, (_, index) => `https://example.com/${index}`).join('\n'));
  assert.equal(result.links.length, 50);
  assert.equal(result.skipped, 1);
  assert.doesNotMatch(batchLinksDialog({ batchLinkText: '</textarea><script>1</script>' }), /<script>/);
});
