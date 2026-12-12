// The theme switch in every page's header: System (no attribute), Light or Dark, kept in localStorage. Loaded in the
// <head> without defer, so a chosen theme is set before the page paints. A chosen theme also picks the matching
// screenshots (<source data-dark>). Without scripts the page follows the system and the switch stays hidden.
(function () {
  function setTheme(t) {
    var d = document.documentElement;
    if (t === 'light' || t === 'dark') d.dataset.theme = t;
    else delete d.dataset.theme;
    document.querySelectorAll('source[data-dark]').forEach(function (s) {
      s.media = t === 'dark' ? 'all' : t === 'light' ? 'not all' : '(prefers-color-scheme: dark)';
    });
  }

  var t = 'system';
  try { t = localStorage.getItem('theme') || 'system'; } catch (e) {}
  if (t !== 'light' && t !== 'dark') t = 'system';
  setTheme(t);

  document.addEventListener('DOMContentLoaded', function () {
    setTheme(t);
    var box = document.querySelector('.theme');
    if (!box) return;
    box.querySelector('[value="' + t + '"]').checked = true;
    box.hidden = false;
    box.addEventListener('change', function (e) {
      try { localStorage.setItem('theme', e.target.value); } catch (err) {}
      setTheme(e.target.value);
    });
  });
})();
