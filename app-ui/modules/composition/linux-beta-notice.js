export const LINUX_BETA_ISSUES_URL = 'https://github.com/CacaPlay/clear-download-manager/issues/new';

export function showProgressDiagnostic(status) {
  return status?.diagnostic === true && status?.linux_beta !== true;
}

export function linuxBetaNoticeMarkup(status, locale) {
  if (status?.linux_beta !== true) return '';
  const english = locale === 'en';
  const message = english
    ? 'Linux support is still in testing and may change.'
    : 'La versión de Linux sigue en pruebas y puede cambiar.';
  const report = english ? 'Report a problem' : 'Reportar un problema';
  const copy = english ? 'Copy' : 'Copiar';
  const copied = english ? 'Copied' : 'Copiado';
  return `<details id="linux-beta-notice" class="linux-beta-notice" data-i18n-skip>
    <summary>Linux beta</summary>
    <div class="linux-beta-notice-panel">
      <p>${message}</p>
      <button type="button" data-linux-beta-report>${report}</button>
      <div class="linux-beta-discord">
        <label>Discord: <input type="text" value="CacaPlay" readonly spellcheck="false"></label>
        <button type="button" data-linux-beta-copy data-copied="${copied}" aria-label="${copy} CacaPlay">${copy}</button>
      </div>
    </div>
  </details>`;
}
