// Purpose: Light and dark theme: apply it before first paint and handle the toggle.
// Caller: Every page head, loaded without defer so the page never flashes the other theme.
// Dependencies: None. Basecoat styles follow the `dark` class on <html>.
// Main functions: apply, toggle click handler, system preference listener.
// Side effects: Sets the `dark` class on <html>, stores the choice in localStorage.

(() => {
  const KEY = 'relay-theme';
  const system = window.matchMedia('(prefers-color-scheme: dark)');
  const stored = () => {
    try {
      return localStorage.getItem(KEY);
    } catch {
      return null;
    }
  };
  const apply = (dark) => {
    document.documentElement.classList.toggle('dark', dark);
    document.querySelectorAll('[data-theme-toggle]').forEach((button) =>
      button.setAttribute('aria-pressed', String(dark)));
  };

  // A stored choice wins. Without one the page follows the system setting.
  const choice = stored();
  apply(choice ? choice === 'dark' : system.matches);
  system.addEventListener('change', (event) => {
    if (!stored()) apply(event.matches);
  });
  // The toggle is parsed after this script, so its pressed state is set once the page is ready.
  document.addEventListener('DOMContentLoaded', () =>
    apply(document.documentElement.classList.contains('dark')));

  document.addEventListener('click', (event) => {
    if (!event.target.closest?.('[data-theme-toggle]')) return;
    const dark = !document.documentElement.classList.contains('dark');
    try {
      localStorage.setItem(KEY, dark ? 'dark' : 'light');
    } catch {
      // Storage can be blocked. The theme still changes for this page.
    }
    apply(dark);
  });
})();
