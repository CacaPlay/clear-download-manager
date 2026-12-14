const MAX_LINKS = 50;
export const MAX_BATCH_TEXT = 12000;

// Review-only: never resolve, fetch or classify these URLs. The existing
// analysis command owns destination, permissions and real source validation.
export function reviewBatchLinks(text) {
  const links = [];
  const seen = new Set();
  let invalid = 0;
  let duplicates = 0;
  let skipped = 0;
  for (const line of String(text || '').slice(0, MAX_BATCH_TEXT).split(/\r?\n/)) {
    const value = line.trim();
    if (!value) continue;
    let url;
    try { url = new URL(value); } catch { invalid += 1; continue; }
    if (!/^https?:\/\//i.test(value) || /\s/.test(value) || url.username || url.password) {
      invalid += 1;
      continue;
    }
    if (seen.has(url.href)) { duplicates += 1; continue; }
    seen.add(url.href);
    if (links.length === MAX_LINKS) { skipped += 1; continue; }
    links.push(value);
  }
  return { links, invalid, duplicates, skipped };
}
