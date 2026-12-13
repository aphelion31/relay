// Purpose: Mount the channel API reference with the dashboard theme.
// Caller: Integration page after the pinned Scalar bundle.
// Dependencies: Scalar API reference, dashboard theme class.
// Main functions: render, theme observer.
// Side effects: Renders the reference and follows theme changes.
(() => {
  const element = document.getElementById('scalar-reference');
  if (!element || !window.Scalar) return;
  const render = () => window.Scalar.createApiReference('#scalar-reference', {
    url: element.dataset.url,
    darkMode: document.documentElement.classList.contains('dark'),
    forceDarkModeState: document.documentElement.classList.contains('dark') ? 'dark' : 'light',
    hideDarkModeToggle: true,
    hideClientButton: true,
    withDefaultFonts: false,
    customCss: ':root { --scalar-color-1: #65701F; --scalar-color-accent: #65701F; }',
  });
  render();
  new MutationObserver(render).observe(document.documentElement, { attributes: true, attributeFilter: ['class'] });
})();
