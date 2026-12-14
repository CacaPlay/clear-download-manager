import { torrentWorkspaceHeading, torrentWorkspaceMarkup } from './torrent-workspace.js';
import { ZEN_NAV_ITEMS } from '../core/constants.js';
import { escapeHtml, jobsForSection, regularDownloadJobs, sectionForLayout, selectedJob, statusCounts } from '../core/model.js';
import { dmIcon, dmNavIcon } from './icons.js';
import { categoryOptions, selectedInspector, settingsPopover } from './shared.js?v=0.95.0-verify-20260911-r4';
import { sectionHeading, specialSectionPanel } from './sections.js';
import { compactStatsMarkup, downloadAreaMarkup, helperChipsMarkup, unifiedSearchMarkup } from './unified.js?v=0.95.5-ui-redesign-20260929-r1';

function zenSidebar(jobs, preferences, activeSection, context = {}) {
  const counts = statusCounts(jobs);
  const experience = context.experienceSettings || {};
  const newsUnread = context.newsHasAttention !== undefined
    ? Boolean(context.newsHasAttention)
    : Boolean(context.availableUpdate?.version) || experience.extensionPromptDecision !== 'declined';
  const collapsed = preferences.sidebarCollapsed;
  const brandIconVariant = context.brandIconVariant || 'celeste';
  const copy = (es, en) => escapeHtml(context.locale === 'en' ? en : es);
  const toggleLabel = collapsed ? copy('Expandir barra lateral', 'Expand sidebar') : copy('Contraer barra lateral', 'Collapse sidebar');
  const closeLabel = copy('Cerrar navegación', 'Close navigation');
  const newsLabel = copy('Notificaciones', 'Notifications');
  const settingsLabel = copy('Ajustes', 'Settings');
  const themeLabel = copy('Cambiar tema', 'Change theme');
  const themeActionLabel = copy('Apariencia: Cambiar tema', 'Appearance: Change theme');
  const componentsLabel = copy('Complementos', 'Add-ons');
  return `<aside id="dm-main-navigation" class="dm-zen-nav ${collapsed ? 'is-collapsed' : ''}">
    <header class="dm-nav-brand">
      <img class="dm-brand-logo dm-brand-mark" data-cdm-brand-logo data-brand-icon-base="./app-ui/assets/brand" src="./app-ui/assets/brand/clear-download-manager-${brandIconVariant}.webp" alt="Clear Download Manager">
      <div class="dm-nav-wordmark" aria-hidden="true"><strong>Clear Download</strong><small>Manager</small></div>
      <button type="button" class="dm-nav-toggle" data-dm-toggle="sidebar" data-dm-nav-toggle aria-controls="dm-main-navigation" aria-expanded="${!collapsed}" aria-label="${toggleLabel}" title="${toggleLabel}"><svg viewBox="0 0 24 24" width="26" height="26" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false"><rect x="3" y="4.5" width="18" height="15" rx="2"/><path d="M9 5v14"/></svg></button>
      <button type="button" class="dm-nav-close" data-dm-toggle="sidebar" data-dm-nav-close aria-controls="dm-main-navigation" aria-label="${closeLabel}" title="${closeLabel}">${dmIcon('x', 18)}</button>
    </header>
    <nav aria-label="${copy('Navegación principal', 'Main navigation')}">${ZEN_NAV_ITEMS.map(([id, label, icon]) => {
      const localized = copy(label, id === 'downloads' ? 'Downloads' : label);
      const active = id === activeSection;
      const count = id === 'running' ? counts.running : id === 'queue' ? counts.queued : id === 'completed' ? counts.completed : 0;
      return `<button type="button" title="${localized}" aria-label="${localized}" class="${active ? 'is-active' : ''}" data-dm-section="${id}"${active ? ' aria-current="page"' : ''}>${dmNavIcon(id) || dmIcon(icon)}<span class="dm-nav-label">${localized}</span>${count ? `<b>${count}</b>` : ''}</button>`;
    }).join('')}<button type="button" title="${componentsLabel}" aria-label="${componentsLabel}" data-dm-open-complements>${dmNavIcon('components')}<span class="dm-nav-label">${componentsLabel}</span></button></nav>
    <footer>
      <button type="button" data-dm-section="news" title="${newsLabel}" aria-label="${newsLabel}" class="dm-news-entry ${activeSection === 'news' ? 'is-active' : ''} ${context.newsUpdateAvailable ? 'has-app-update' : ''} ${context.componentUpdates?.length ? 'has-component-update' : ''}"${activeSection === 'news' ? ' aria-current="page"' : ''}>${dmNavIcon('news')}<span class="dm-nav-label">${newsLabel}</span>${newsUnread ? `<i class="dm-news-dot" aria-label="${copy('Hay novedades sin leer', 'Unread updates')}"></i>` : ''}</button>
      <button type="button" data-dm-open-settings title="${settingsLabel}" aria-label="${settingsLabel}" class="dm-settings-entry">${dmNavIcon('settings')}<span class="dm-nav-label">${settingsLabel}</span></button>
      <button type="button" data-dm-theme-toggle title="${themeLabel}" aria-label="${themeActionLabel}"><span class="dm-theme-toggle-icons">${dmNavIcon('sun')}${dmNavIcon('moon')}</span><span class="dm-nav-label">${copy('Apariencia', 'Appearance')}</span></button>
    </footer>
  </aside>`;
}

function selectionControlsMarkup(context) {
  const t = (key, fallback) => context.translate?.(key) || fallback;
  const escape = (value) => escapeHtml(value);
  const selectedCount = Number(context.selectedJobIds?.size || 0);
  const visible = Array.isArray(context.visible) ? context.visible : [];
  const allVisibleSelected = Boolean(visible.length) && visible.every((job) => context.selectedJobIds?.has(Number(job.id)));
  return context.selectionMode
    ? `<div class="dm-selection-tools"><button type="button" class="dm-select-all-compact" data-dm-select-all-visible title="${escape(t(allVisibleSelected ? 'Quitar selección visible' : 'Seleccionar todas las descargas visibles', allVisibleSelected ? 'Quitar selección visible' : 'Seleccionar todas las descargas visibles'))}" aria-label="${escape(t(allVisibleSelected ? 'Quitar selección visible' : 'Seleccionar todas las descargas visibles', allVisibleSelected ? 'Quitar selección visible' : 'Seleccionar todas las descargas visibles'))}">${dmIcon(allVisibleSelected ? 'x' : 'check', 18)}<span>${escape(t(allVisibleSelected ? 'Ninguna' : 'Visibles', allVisibleSelected ? 'Ninguna' : 'Visibles'))}</span></button><select data-dm-bulk-priority aria-label="${escape(t('Cambiar prioridad de la selección', 'Cambiar prioridad de la selección'))}" ${selectedCount ? '' : 'disabled'}><option value="">${escape(t('Prioridad…', 'Prioridad…'))}</option><option value="high">${escape(t('Alta', 'Alta'))}</option><option value="normal">${escape(t('Normal', 'Normal'))}</option><option value="low">${escape(t('Baja', 'Baja'))}</option></select><button type="button" class="is-danger" data-dm-bulk-delete ${selectedCount ? '' : 'disabled'}>${dmIcon('trash', 18)}<span>${escape(t('Eliminar', 'Eliminar'))} ${selectedCount || ''}</span></button><button type="button" data-dm-selection-toggle title="${escape(t('Salir de selección', 'Salir de selección'))}" aria-label="${escape(t('Salir de selección', 'Salir de selección'))}">${dmIcon('x', 18)}</button></div>`
    : `<button type="button" class="dm-selection-toggle" data-dm-selection-toggle title="${escape(t('Seleccionar descargas', 'Seleccionar descargas'))}">${dmIcon('check', 18)}<span>${escape(t('Seleccionar', 'Seleccionar'))}</span></button>`;
}

function newDownloadMenuMarkup(context) {
  const t = (key, fallback) => context.translate?.(key) || fallback;
  const disabled = Boolean(context.selectionMode);
  const open = Boolean(context.addMenuOpen) && !disabled;
  return `<div class="dm-add-split">
    <button type="button" class="dm-primary-button dm-add-menu-toggle" data-dm-add-menu-toggle aria-expanded="${open ? 'true' : 'false'}" ${disabled ? 'disabled aria-disabled="true"' : ''}>${dmIcon('plus', 17)}<span>${t('Nueva descarga', 'Nueva descarga')}</span>${dmIcon('chevron', 15)}</button>
    <div class="dm-add-dropdown" data-dm-add-menu role="group" aria-label="${t('Accesos de entrada', 'Accesos de entrada')}" ${open ? '' : 'hidden'}>${helperChipsMarkup({ disabled, translate: context.translate })}</div>
  </div>`;
}

function sortControlMarkup(context) {
  const t = (key, fallback) => context.translate?.(key) || fallback;
  const options = [
    ['newest', 'Recientes'],
    ['oldest', 'Más antiguos'],
    ['name', 'Nombre (A-Z)'],
    ['size', 'Tamaño ↓']
  ];
  const selected = options.some(([value]) => value === context.preferences?.sortOrder)
    ? context.preferences.sortOrder : 'newest';
  return `<label class="dm-sort-control"><span class="dm-visually-hidden">${t('Ordenar', 'Ordenar')}</span><select data-dm-sort-select aria-label="${t('Ordenar descargas', 'Ordenar descargas')}">${options.map(([value, label]) => `<option value="${value}" ${value === selected ? 'selected' : ''}>${t(label, label)}</option>`).join('')}</select>${dmIcon('chevron', 15)}</label>`;
}

export function downloadToolbarMarkup(context) {
  const visible = Array.isArray(context.visible) ? context.visible : [];
  return `<div class="dm-zen-secondary-row">
    <div class="dm-zen-secondary-actions">${newDownloadMenuMarkup(context)}${categoryOptions(context.jobs || [], context.preferences?.category || 'all', Boolean(context.categoryMenuOpen), context.translate)}</div>
    <span class="dm-toolbar-divider" aria-hidden="true"></span>
    <div class="dm-zen-toolbar-actions">${selectionControlsMarkup({ ...context, visible })}${sortControlMarkup(context)}<button type="button" class="dm-details-toggle" data-dm-toggle="inspector" title="Mostrar detalles" aria-label="Mostrar detalles">${dmIcon('panel', 18)}</button></div>
  </div>`;
}

function zenDownloads(context, visible, visualSelectedId) {
  return `<section class="dm-zen-workspace">
    ${downloadAreaMarkup(context, visible, visualSelectedId)}
  </section>`;
}

export function renderZenSidebar(context) {
  const { jobs, preferences, mobileSidebarOpen, mobileInspectorOpen, settingsOpen = false, schedules = [] } = context;
  const activeSection = sectionForLayout(preferences);
  const downloads = regularDownloadJobs(jobs);
  const visible = jobsForSection(jobs, preferences, activeSection);
  const selected = context.inspectorJob || selectedJob(visible.length ? visible : downloads, preferences);
  const special = specialSectionPanel(activeSection, { ...context, jobs: downloads, schedules });
  const isTorrents = activeSection === 'torrents';
  const isNews = activeSection === 'news';
  const content = isTorrents ? torrentWorkspaceMarkup(context.locale)
    : special || zenDownloads(context, visible, context.visualSelectedId ?? null);
  const navigationLabel = context.locale === 'en' ? 'Open navigation' : 'Abrir navegación';
  const mobileNavigation = `<button type="button" class="dm-mobile-menu" data-dm-toggle="sidebar" data-dm-nav-launcher aria-controls="dm-main-navigation" aria-expanded="${Boolean(mobileSidebarOpen)}" aria-label="${navigationLabel}">${dmIcon('panel', 20)}</button>`;
  return `<section class="dm-root dm-zen-sidebar ${isNews ? 'is-news-surface' : ''} ${isTorrents ? 'is-torrent-surface' : ''} ${preferences.sidebarCollapsed ? 'has-collapsed-sidebar' : ''} ${preferences.inspectorCollapsed ? 'has-collapsed-inspector' : ''} ${preferences.compactRows ? 'is-compact' : ''} ${mobileSidebarOpen ? 'dm-mobile-sidebar-open' : ''} ${mobileInspectorOpen ? 'dm-mobile-inspector-open' : ''}">
    ${zenSidebar(downloads, preferences, activeSection, context)}
    <main class="dm-zen-main">
       ${isTorrents ? `<div class="dm-mobile-nav-heading">${mobileNavigation}${torrentWorkspaceHeading(context.locale)}</div>` : isNews ? `<div class="dm-mobile-nav-news">${mobileNavigation}</div>` : `<header class="dm-zen-top">${mobileNavigation}${unifiedSearchMarkup(context, 'zen')}<div class="dm-zen-head-actions">${compactStatsMarkup(downloads)}</div>${downloadToolbarMarkup({ ...context, jobs: downloads, visible })}</header>`}
      <div class="dm-zen-content ${isNews ? 'dm-news-content' : ''}">${activeSection === 'downloads' || activeSection === 'queue' || activeSection === 'running' || activeSection === 'completed' || activeSection === 'history' || isNews || isTorrents ? '' : sectionHeading(activeSection, visible.length)}${content}</div>
    </main>
    ${isTorrents || (preferences.inspectorCollapsed && !mobileInspectorOpen) ? '' : selectedInspector(selected, preferences)}
    ${settingsPopover(preferences, settingsOpen, context)}
  </section>`;
}
