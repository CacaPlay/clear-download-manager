// Ratios keep the split useful when the window changes size. The chosen
// layout survives view rerenders and section switches in this session.
export function bindTorrentResize(workspace, state) {
  const split = workspace.querySelector('[data-dm-torrent-split]');
  const transfers = workspace.querySelector('.dm-torrent-jobs');
  const table = transfers.querySelector('.dm-torrent-queue');
  const columns = [...table.querySelectorAll('col')];
  const headers = [...table.querySelectorAll('thead th')];
  const handles = [...table.querySelectorAll('[data-dm-torrent-column-resize]')];
  const clamp = (value, min, max) => Math.min(max, Math.max(min, value));
  const availableHeight = () => transfers.offsetHeight + workspace.querySelector('.dm-torrent-inspector').offsetHeight;
  const minWidth = (i) => Math.min([130, 95, 72, 112, 94, 72, 56][i], headers[i].offsetWidth);

  function syncAria() {
    if (!split.hidden) {
      split.setAttribute('aria-valuemin', 24);
      split.setAttribute('aria-valuemax', 57);
      split.setAttribute('aria-valuenow', Math.round(100 * transfers.offsetHeight / Math.max(1, availableHeight())));
    }
    handles.forEach((handle, i) => {
      const width = headers[i].offsetWidth;
      handle.setAttribute('aria-valuemin', minWidth(i));
      handle.setAttribute('aria-valuemax', width + headers[i + 1].offsetWidth - minWidth(i + 1));
      handle.setAttribute('aria-valuenow', width);
    });
  }

  function setSplit(ratio) {
    state.torrentTransferRatio = ratio == null ? undefined : clamp(ratio, .24, .57);
    if (ratio == null) workspace.style.removeProperty('--dm-torrent-manual-height');
    else workspace.style.setProperty('--dm-torrent-manual-height', `calc((100% - .875rem) * ${state.torrentTransferRatio})`);
    syncAria();
  }

  function setColumns(widths) {
    state.torrentColumnWidths = widths || undefined;
    columns.forEach((column, i) => { column.style.width = widths ? `${widths[i]}px` : ''; });
    syncAria();
  }

  function resizeColumn(index, widths, delta, min, neighborMin) {
    const next = widths.slice();
    const change = clamp(delta, min - widths[index], widths[index + 1] - neighborMin);
    next[index] += change;
    next[index + 1] -= change;
    setColumns(next);
  }

  function bindGrip(handle, axis, read, reset) {
    const vertical = axis === 'Y';
    const coordinate = (event) => event[`client${axis}`];
    let drag;
    handle.addEventListener('pointerdown', (event) => {
      if (event.button !== 0 || !event.isPrimary) return;
      const session = read();
      handle.setPointerCapture(event.pointerId);
      drag = { id: event.pointerId, start: coordinate(event), ...session };
      workspace.dataset.dmResizing = vertical ? 'rows' : 'columns';
    });
    handle.addEventListener('pointermove', (event) => {
      if (drag?.id === event.pointerId) drag.apply(coordinate(event) - drag.start);
    });
    handle.addEventListener('lostpointercapture', () => {
      drag = undefined;
      delete workspace.dataset.dmResizing;
    });
    handle.addEventListener('click', (event) => {
      if (event.detail === 2) reset();
    });
    handle.addEventListener('focus', syncAria);
    handle.addEventListener('keydown', (event) => {
      const key = event.key;
      if (key === 'Enter') {
        event.preventDefault();
        reset();
      } else if (key === (vertical ? 'ArrowUp' : 'ArrowLeft') || key === (vertical ? 'ArrowDown' : 'ArrowRight')) {
        event.preventDefault();
        read().apply((key === 'ArrowUp' || key === 'ArrowLeft' ? -1 : 1) * (event.shiftKey ? 32 : 12));
      }
    });
  }

  bindGrip(split, 'Y', () => {
    const start = transfers.offsetHeight;
    const available = Math.max(1, availableHeight());
    return { apply: (delta) => setSplit((start + delta) / available) };
  }, () => setSplit(null));

  handles.forEach((handle, index) => bindGrip(handle, 'X', () => {
    const widths = headers.map(header => header.offsetWidth);
    const min = minWidth(index);
    const neighborMin = minWidth(index + 1);
    return { apply: (delta) => resizeColumn(index, widths, delta, min, neighborMin) };
  }, () => setColumns(null)));

  setSplit(state.torrentTransferRatio);
  setColumns(state.torrentColumnWidths);
  return syncAria;
}
