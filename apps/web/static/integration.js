// Purpose: Mount the channel API reference with the dashboard theme.
// Caller: Integration page after the pinned Scalar bundle.
// Dependencies: Scalar API reference, dashboard theme class.
// Main functions: config, theme observer.
// Side effects: Renders the reference and follows theme changes.
(() => {
  const element = document.getElementById('scalar-reference');
  if (!element || !window.Scalar) return;
  const config = () => {
    const dark = document.documentElement.classList.contains('dark');
    return {
      url: element.dataset.url,
      darkMode: dark,
      forceDarkModeState: dark ? 'dark' : 'light',
      hideDarkModeToggle: true,
      hideClientButton: true,
      // No Developer Tools bar or Ask AI: the page is a reference, not a playground.
      showDeveloperTools: 'never',
      agent: { disabled: true },
      withDefaultFonts: false,
      customCss: ':root { --scalar-color-accent: #65701F; }',
    };
  };
  const app = window.Scalar.createApiReference('#scalar-reference', config());
  // Follow the dashboard theme toggle without mounting a second reference.
  new MutationObserver(() => app?.updateConfiguration?.(config())).observe(document.documentElement, { attributes: true, attributeFilter: ['class'] });
})();
