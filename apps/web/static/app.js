// Purpose: Dashboard glue between HTMX responses and Basecoat components.
// Caller: base.html, loaded after htmx and Basecoat.
// Dependencies: htmx 2, Basecoat (toaster.toast, sidebar.toggle, select change event).
// Main functions: toast and dialog events, backdrop close, copy, channel switch.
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

document.addEventListener('click', async (event) => {
  const open = event.target.closest('[data-open-dialog]');
  if (open) document.getElementById(open.dataset.openDialog)?.showModal();

  const close = event.target.closest('[data-close-dialog]');
  if (close) close.closest('dialog')?.close();
  if (backdropPress && event.target === backdropPress) backdropPress.close();
  backdropPress = null;

  event.target.closest('[data-remove-row]')?.closest('.header-row')?.remove();

  const toggle = event.target.closest('[data-sidebar-toggle]');
  if (toggle) document.getElementById(toggle.dataset.sidebarToggle)?.toggle();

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
