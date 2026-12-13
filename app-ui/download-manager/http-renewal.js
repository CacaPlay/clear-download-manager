const labels = {
  es: {
    title: 'Renovar enlace',
    url: 'Nuevo enlace directo',
    body: 'Si el enlace caducó, copia uno nuevo del mismo archivo. Solo se reanudará si coincide con la descarga guardada.',
    submit: 'Verificar y reanudar',
    verifying: 'Verificando el enlace…',
    queued: 'Enlace verificado. La descarga quedó en cola para reanudarse.',
    rejected: 'No se pudo verificar el enlace. Los datos parciales se conservaron.',
  },
  en: {
    title: 'Renew link',
    url: 'New direct link',
    body: 'If your link expired, copy a new one for the same file. The download will resume only if the file matches.',
    submit: 'Verify and resume',
    verifying: 'Verifying the link…',
    queued: 'Link verified. The download is queued to resume.',
    rejected: 'Could not verify the link. Partial data was kept.',
  },
};

export function httpRenewalLabels(locale) {
  return String(locale || '').toLowerCase().startsWith('en') ? labels.en : labels.es;
}

export function canRenewHttpLink(job) {
  return job?.engine === 'http-range' && ['failed', 'paused'].includes(job.status) && job.downloadedBytes > 0;
}

export function bindHttpLinkRenewal(root, context, state, rerender) {
  const form = root.querySelector('[data-dm-http-renew-form]');
  if (!form) return;
  const id = Number(form.dataset.dmHttpRenewForm);
  const feedback = form.querySelector('[data-dm-http-renew-status]');
  const submit = root.querySelector('[data-dm-http-renew-submit]');
  const input = form.elements.replacement;
  const active = state.httpRenewals ??= new Set();
  const copy = httpRenewalLabels(state.locale);
  const setBusy = (busy) => {
    submit.disabled = input.disabled = busy;
    form.setAttribute('aria-busy', String(busy));
    if (busy) feedback.textContent = copy.verifying;
  };
  setBusy(active.has(id));
  form.addEventListener('submit', async (event) => {
    event.preventDefault();
    const replacement = input.value.trim();
    if (!replacement || !Number.isSafeInteger(id) || id < 1 || active.has(id)) return;
    active.add(id);
    setBusy(true);
    const isCurrent = () => state.modal === 'http-renew' && state.modalJobId === id;
    try {
      await context.invoke('renew_http_download_link', { id, replacement });
    } catch {
      if (form.isConnected) {
        setBusy(false);
        feedback.textContent = copy.rejected;
        input.focus();
      } else if (isCurrent()) {
        // A theme/layout refresh may have replaced the original form.
        context.onToast?.(copy.rejected, 'error');
        queueMicrotask(rerender);
      }
      return;
    } finally {
      active.delete(id);
    }
    if (isCurrent()) {
      state.modal = '';
      state.modalJobId = null;
      rerender();
    }
    context.onToast?.(copy.queued, 'success');
    await context.onRefresh?.({ liveOnly: true, changedJobIds: new Set([String(id)]) });
  });
}
