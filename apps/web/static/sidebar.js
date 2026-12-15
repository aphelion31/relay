// Purpose: Keep the desktop sidebar collapsed or open across pages, without a flash on load.
// Caller: base.html, first child of #sidebar, so it runs before Basecoat (deferred) initialises the sidebar.
// Dependencies: Basecoat sidebar data-initial-open; localStorage key relay-sidebar, written by app.js.
// Main functions: none (runs once).
// Side effects: Sets data-initial-open="false" on #sidebar when the user collapsed it last time.
(() => {
  try {
    if (localStorage.getItem('relay-sidebar') === 'closed') document.getElementById('sidebar')?.setAttribute('data-initial-open', 'false');
  } catch {
    // Storage blocked: the sidebar opens, as it does by default.
  }
})();
