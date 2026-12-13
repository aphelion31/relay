document.addEventListener('change', (event) => { if (event.target.matches('[data-channel-switch]')) window.location.assign(event.target.value); });
document.addEventListener('htmx:historyRestore', () => window.basecoat?.initAll({force:true}));
document.body.addEventListener('relayToast', (event) => { const toaster = document.getElementById('toasts'); if (toaster?.toast) toaster.toast({title:event.detail.message}); });
document.body.addEventListener('closeDialog', () => document.querySelectorAll('dialog[open]').forEach(dialog => dialog.close()));
document.body.addEventListener('htmx:beforeSwap', (event) => { if (event.detail.xhr.status === 422) { event.detail.shouldSwap = true; event.detail.isError = false; } });
document.body.addEventListener('htmx:afterSwap', (event) => { event.detail.target.querySelectorAll('dialog[data-autoshow]').forEach(dialog => dialog.showModal()); });
document.addEventListener('click', async (event) => {
  const open = event.target.closest('[data-open-dialog]'); if (open) document.getElementById(open.dataset.openDialog)?.showModal();
  const close = event.target.closest('[data-close-dialog], [data-dialog-close]'); if (close) close.closest('dialog')?.close();
  const toggle = event.target.closest('[data-sidebar-toggle]'); if (toggle) document.getElementById(toggle.dataset.sidebarToggle)?.toggle();
  const copy = event.target.closest('[data-copy]'); if (copy) { const input = document.querySelector(copy.dataset.copy); try { await navigator.clipboard.writeText(input.value); document.getElementById('toasts')?.toast({title:'URL disalin'}); } catch { document.getElementById('toasts')?.toast({title:'URL tidak dapat disalin'}); } }
});
