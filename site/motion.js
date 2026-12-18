// The landing page's motion: words arriving in the hero, sections rising into view, the feature screenshots held
// in one sticky frame that crossfades as you read, numbers counting up and the privacy heading "decrypting".
// Everything is decoration over a page that reads the same without it: with scripts off, with the system's reduced
// motion, or after Pause motion (kept in localStorage), nothing moves and nothing is hidden.
(function () {
  var root = document.documentElement;
  var reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
  var paused = false;
  try { paused = localStorage.getItem('motion') === 'off'; } catch (e) {}
  if (!reduced.matches && !paused) root.classList.add('motion');

  function on() { return root.classList.contains('motion'); }

  document.addEventListener('DOMContentLoaded', function () {
    var toggle = document.querySelector('.motion-toggle');
    if (toggle && !reduced.matches) {
      toggle.hidden = false;
      var label = function () {
        toggle.setAttribute('aria-pressed', String(!on()));
        toggle.textContent = on() ? 'Pause motion' : 'Play motion';
      };
      label();
      toggle.addEventListener('click', function () {
        root.classList.toggle('motion');
        try { localStorage.setItem('motion', on() ? 'on' : 'off'); } catch (e) {}
        label();
        if (on()) start();
      });
    }
    if (on()) start();
  });

  var started = false;
  function start() {
    if (started) return;
    started = true;
    words();
    reveals();
    stage();
  }

  // The hero heading's words arrive one after another; the heading itself keeps its text for screen readers.
  function words() {
    var h = document.querySelector('.hero h1');
    if (!h) return;
    h.setAttribute('aria-label', h.textContent);
    var parts = h.textContent.split(/(\s+)/);
    h.textContent = '';
    var n = 0;
    parts.forEach(function (p) {
      if (/^\s+$/.test(p)) { h.appendChild(document.createTextNode(p)); return; }
      var s = document.createElement('span');
      s.className = 'word';
      s.setAttribute('aria-hidden', 'true');
      s.style.animationDelay = 80 + n++ * 70 + 'ms';
      s.textContent = p;
      h.appendChild(s);
    });
  }

  // Sections rise in once as they enter the window; numbers count up and the privacy heading resolves with them.
  function reveals() {
    var targets = document.querySelectorAll(
      '.section-head, .two > *, .checks li, .task-text, .task > .frame, .compact li, .stats li, .install-main, .install > div, .more-title'
    );
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (e) {
        if (!e.isIntersecting) return;
        e.target.classList.add('in');
        e.target.querySelectorAll('[data-count]').forEach(count);
        e.target.querySelectorAll('[data-decrypt]').forEach(decrypt);
        io.unobserve(e.target);
      });
    }, { rootMargin: '0px 0px -8% 0px' });
    targets.forEach(function (t, i) {
      t.classList.add('reveal');
      // siblings in a list arrive a beat apart
      var prev = t.previousElementSibling;
      if (prev && prev.classList.contains('reveal')) t.style.transitionDelay = Math.min(i % 6, 5) * 60 + 'ms';
      io.observe(t);
    });
  }

  function count(el) {
    var end = parseFloat(el.dataset.count);
    var places = (el.dataset.count.split('.')[1] || '').length;
    var t0 = performance.now();
    var fmt = function (v) { return v.toLocaleString('en', { minimumFractionDigits: places, maximumFractionDigits: places }); };
    (function step(now) {
      var k = Math.min((now - t0) / 1400, 1);
      var eased = 1 - Math.pow(1 - k, 4);
      el.textContent = fmt(on() ? end * eased : end);
      if (k < 1 && on()) requestAnimationFrame(step);
      else el.textContent = fmt(end);
    })(t0);
  }

  // Glyphs settle into the real letters from left to right, like a sealed file opening.
  function decrypt(el) {
    var text = el.textContent;
    var glyphs = 'ABCDEFGHJKLMNPQRSTUVWXYZ0123456789#%&*+=<>/';
    el.setAttribute('aria-label', text);
    var t0 = performance.now();
    (function step(now) {
      var shown = Math.floor(((now - t0) / 1100) * text.length);
      if (shown >= text.length || !on()) { el.textContent = text; el.removeAttribute('aria-label'); return; }
      var out = '';
      for (var i = 0; i < text.length; i++) {
        out += i < shown || text[i] === ' ' ? text[i] : glyphs[(Math.random() * glyphs.length) | 0];
      }
      el.textContent = out;
      requestAnimationFrame(step);
    })(t0);
  }

  // On a wide window the feature screenshots sit in one sticky frame beside the text and crossfade to the feature
  // being read. The frame's copies are decoration (aria-hidden); each feature keeps its own picture and alt text,
  // only visually hidden, so a screen reader meets them in order.
  function stage() {
    var tasks = Array.prototype.slice.call(document.querySelectorAll('.task'));
    if (tasks.length < 2 || !window.matchMedia('(min-width: 62rem)').matches) return;
    var box = document.createElement('div');
    box.className = 'scrolly';
    tasks[0].parentNode.insertBefore(box, tasks[0]);
    var list = document.createElement('div');
    list.className = 'scrolly-text';
    var frame = document.createElement('div');
    frame.className = 'scrolly-stage frame';
    frame.setAttribute('aria-hidden', 'true');
    box.appendChild(list);
    box.appendChild(frame);
    var shots = tasks.map(function (t, i) {
      list.appendChild(t);
      var fig = t.querySelector('figure');
      var copy = fig.querySelector('picture').cloneNode(true);
      copy.querySelector('img').alt = '';
      copy.querySelector('img').loading = i < 2 ? 'eager' : 'lazy';
      fig.classList.add('vh');
      if (i === 0) copy.classList.add('on');
      frame.appendChild(copy);
      return copy;
    });
    // theme.js already set the media of the sources it saw; the copies follow the chosen theme too
    var themed = document.querySelector('.hero source[data-dark]');
    if (themed) frame.querySelectorAll('source[data-dark]').forEach(function (s) { s.media = themed.media; });
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (e) {
        if (!e.isIntersecting) return;
        var i = tasks.indexOf(e.target);
        shots.forEach(function (s, j) { s.classList.toggle('on', j === i); });
        tasks.forEach(function (t, j) { t.classList.toggle('current', j === i); });
      });
    }, { rootMargin: '-45% 0px -45% 0px' });
    tasks.forEach(function (t) { io.observe(t); });
  }
})();
