(function () {
  try {
    var stored = localStorage.getItem('color-scheme');
    var meta = document.querySelector('meta[name="color-scheme"]');
    if (meta && (stored === 'light' || stored === 'dark')) {
      meta.content = stored;
    }
  } catch (e) {
    // Ignore storage access errors in restricted contexts
  }
})();
