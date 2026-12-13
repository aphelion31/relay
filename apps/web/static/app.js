// Purpose: Dashboard glue between HTMX responses and Basecoat components.
// Caller: base.html, loaded after htmx and Basecoat.
// Dependencies: htmx 2, Basecoat (toaster.toast, sidebar.toggle, select change event).
// Main functions: toast and dialog events, backdrop close, copy, channel switch, toggleSidebar (button and Ctrl+B).
// Side effects: Opens and removes dialogs, writes to the clipboard, navigates, stores the sidebar state in localStorage.

const toast = (message, variant) =>
  document.getElementById('toasts')?.toast({ title: message, category: variant === 'error' ? 'error' : 'success' });

// Server events sent through the HX-Trigger header (see shell::notify).
document.body.addEventListener('relayToast', (event) => toast(event.detail.message, event.detail.variant));
document.body.addEventListener('closeDialog', () =>
  document.querySelectorAll('dialog[open]').forEach((dialog) => dialog.close()));

// Validation errors answer 422 with the form to show again.
document.body.addEventListener('htmx:beforeSwap', (event) => {
  if (event.detail.xhr.status === 422) {
    event.detail.shouldSwap = true;
    event.detail.isError = false;
  }
});
document.body.addEventListener('htmx:responseError', () => toast('Permintaan gagal, coba lagi', 'error'));
document.body.addEventListener('htmx:sendError', () => toast('Server tidak dapat dihubungi', 'error'));

// A dialog swapped into #dialog-root opens itself and is removed once closed.
document.body.addEventListener('htmx:afterSwap', (event) =>
  event.detail.target.querySelectorAll('dialog[data-autoshow]').forEach((dialog) => dialog.showModal()));
document.addEventListener('close', (event) => {
  if (event.target.matches?.('dialog[data-autoshow]')) event.target.remove();
}, true);

document.addEventListener('htmx:historyRestore', () => window.basecoat?.initAll({ force: true }));

// The Basecoat select reports its choice in event.detail.value.
document.addEventListener('change', (event) => {
  const next = event.detail?.value;
  if (event.target.matches?.('[data-channel-switch]') && next && next !== event.target.dataset.current) {
    window.location.assign(next);
  }
});

// A press that starts and ends on the backdrop closes a dialog. Alert dialogs wait for an answer.
let backdropPress = null;
document.addEventListener('pointerdown', (event) => {
  backdropPress = event.target.matches?.('dialog.dialog') ? event.target : null;
});

// Collapse or open the sidebar. On desktop the choice is kept for the next page (sidebar.js reads it).
const desktop = window.matchMedia('(min-width: 768px)');
function syncSidebarButton() {
  const open = document.getElementById('sidebar')?.getAttribute('aria-hidden') !== 'true';
  document.querySelectorAll('[data-sidebar-toggle]').forEach((button) => button.setAttribute('aria-expanded', String(open)));
  return open;
}
function toggleSidebar() {
  const sidebar = document.getElementById('sidebar');
  if (typeof sidebar?.toggle !== 'function') return;
  sidebar.toggle();
  requestAnimationFrame(() => {
    const open = syncSidebarButton();
    if (desktop.matches) {
      try {
        localStorage.setItem('relay-sidebar', open ? 'open' : 'closed');
      } catch {
        // Storage blocked: the choice lasts for this page only.
      }
    }
  });
}
document.addEventListener('DOMContentLoaded', () => requestAnimationFrame(syncSidebarButton));
desktop.addEventListener('change', () => requestAnimationFrame(syncSidebarButton));
// Ctrl+B or Cmd+B, as in editors, unless typing in a field.
document.addEventListener('keydown', (event) => {
  if (event.key.toLowerCase() !== 'b' || !(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
  if (event.target.closest('input, textarea, select, [contenteditable]')) return;
  event.preventDefault();
  toggleSidebar();
});

document.addEventListener('click', async (event) => {
  const open = event.target.closest('[data-open-dialog]');
  if (open) document.getElementById(open.dataset.openDialog)?.showModal();

  const close = event.target.closest('[data-close-dialog]');
  if (close) close.closest('dialog')?.close();
  if (backdropPress && event.target === backdropPress) backdropPress.close();
  backdropPress = null;

  event.target.closest('[data-remove-row]')?.closest('.header-row')?.remove();

  const toggle = event.target.closest('[data-sidebar-toggle]');
  if (toggle) toggleSidebar();

  const copy = event.target.closest('[data-copy-from]');
  if (copy) {
    try {
      await navigator.clipboard.writeText(document.querySelector(copy.dataset.copyFrom).value);
      toast('Disalin');
    } catch {
      toast('Tidak dapat menyalin', 'error');
    }
  }
});
