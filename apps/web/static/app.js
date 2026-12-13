// Purpose: Dashboard glue between HTMX responses and Basecoat components.
// Caller: base.html, loaded after htmx and Basecoat.
// Dependencies: htmx 2, Basecoat (toaster.toast, sidebar.toggle).
// Main functions: toast and dialog events, copy, channel switch.
// Side effects: Opens and removes dialogs, writes to the clipboard, navigates.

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

document.addEventListener('change', (event) => {
  if (event.target.matches('[data-channel-switch]')) window.location.assign(event.target.value);
});

document.addEventListener('click', async (event) => {
  const open = event.target.closest('[data-open-dialog]');
  if (open) document.getElementById(open.dataset.openDialog)?.showModal();

  const close = event.target.closest('[data-close-dialog]');
  if (close) close.closest('dialog')?.close();

  event.target.closest('[data-remove-row]')?.closest('.header-row')?.remove();

  const toggle = event.target.closest('[data-sidebar-toggle]');
  if (toggle) document.getElementById(toggle.dataset.sidebarToggle)?.toggle();

  const copy = event.target.closest('[data-copy]');
  if (copy) {
    try {
      await navigator.clipboard.writeText(document.querySelector(copy.dataset.copy).value);
      toast('Disalin');
    } catch {
      toast('Tidak dapat menyalin', 'error');
    }
  }
});
