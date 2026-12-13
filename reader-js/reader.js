/* The reader script, shared by every platform. Served by the core as /__reader/reader.js and
   linked into each chapter.

   Battery rule: no timers, no polling, no animation loops. The script only runs when something
   happens (a tap, a key, a resize, a font or picture arriving), and a still page costs nothing.

   Messages to the platform app (JSON strings):
     {type:"ready"|"page", page, pages, progression, ms}   page shown (progression = page/pages)
     {type:"boundary", dir:"next"|"prev"}                  turn past the chapter's first/last page
     {type:"menu"}                                         tap in the middle of the page
     {type:"link", href}                                   link to another file of the book
     {type:"external", href}                               link out of the book (ask before opening)
   Commands from the app: reader.next(), reader.prev(), reader.goTo(progression), reader.state(),
   reader.restyle() after each settings change in the core.

   Where to start comes in the URL's fragment: #rp=0.42 (progression), #rp=end, or #anchor. */
(function () {
  'use strict';

  var root = document.documentElement;
  var page = 0;
  var pages = 1;
  var width = 0;
  var started = false;
  var rtl = false;

  function post(msg) {
    var s = JSON.stringify(msg);
    var w = window;
    if (w.webkit && w.webkit.messageHandlers && w.webkit.messageHandlers.reader) {
      w.webkit.messageHandlers.reader.postMessage(s); // Apple (WKWebView) and Linux (WebKitGTK)
    } else if (w.ReaderBridge && w.ReaderBridge.post) {
      w.ReaderBridge.post(s); // Android
    } else if (w.chrome && w.chrome.webview) {
      w.chrome.webview.postMessage(s); // Windows (WebView2)
    }
  }

  // Web views leave the root's end padding out of the scroll width, so the last page could
  // not scroll fully into view. A 1-pixel marker at the far edge of the last page fixes that.
  var marker = null;

  // The screen's width. Not innerWidth: Android's WebView widens its layout viewport to cover
  // content beyond the screen (all the pages), and innerWidth follows it.
  function viewWidth() {
    return root.clientWidth || window.innerWidth || 1;
  }

  function measure() {
    width = viewWidth();
    rtl = getComputedStyle(root).direction === 'rtl';
    if (marker) marker.style.display = 'none';
    var sw = root.scrollWidth;
    pages = Math.max(1, Math.ceil((sw - 2) / width));
    if (!marker && document.body) {
      marker = document.createElement('div');
      marker.setAttribute('aria-hidden', 'true');
      marker.style.cssText = 'position:absolute;top:0;width:1px;height:1px;visibility:hidden;';
      document.body.appendChild(marker);
    }
    if (marker) {
      marker.style.display = 'block';
      marker.style[rtl ? 'right' : 'left'] = (pages * width - 1) + 'px';
    }
  }

  function progression() {
    return pages > 0 ? page / pages : 0;
  }

  function report(type) {
    post({ type: type, page: page, pages: pages, progression: progression(), ms: Math.round(performance.now()) });
  }

  function show(n, type) {
    page = Math.max(0, Math.min(pages - 1, n));
    var x = page * width;
    window.scrollTo(rtl ? -x : x, 0);
    report(type || 'page');
  }

  function pageOf(el) {
    var r = el.getBoundingClientRect();
    var x = rtl ? (viewWidth() - r.right) - window.scrollX : r.left + window.scrollX;
    return Math.floor(Math.abs(x) / width);
  }

  function target(hash) {
    if (!hash) return 0;
    var h = decodeURIComponent(hash.replace(/^#/, ''));
    if (h === 'rp=end') return pages - 1;
    var m = /^rp=([0-9.]+)$/.exec(h);
    if (m) return Math.floor(parseFloat(m[1]) * pages + 1e-6);
    var el = document.getElementById(h) || document.getElementsByName(h)[0];
    return el ? pageOf(el) : 0;
  }

  function next() {
    if (page < pages - 1) show(page + 1);
    else post({ type: 'boundary', dir: 'next' });
  }

  function prev() {
    if (page > 0) show(page - 1);
    else post({ type: 'boundary', dir: 'prev' });
  }

  function relayout() {
    var p = progression();
    measure();
    show(Math.floor(p * pages + 1e-6));
  }

  function start() {
    if (started) return;
    started = true;
    measure();
    show(target(location.hash), 'ready');
    // Pictures and fonts that arrive later change the number of pages; follow them, keeping
    // the place. (The body's own size doesn't change when columns are added, so watching it is
    // not enough.) All of these are events: nothing runs while nothing happens.
    var natural = function () {
      if (marker) marker.style.display = 'none';
      var w = root.scrollWidth;
      if (marker) marker.style.display = 'block';
      return w;
    };
    var lastW = natural();
    var check = function () {
      var w = natural();
      if (w !== lastW) {
        lastW = w;
        relayout();
      }
    };
    if (window.ResizeObserver) new ResizeObserver(check).observe(document.body || root);
    if (document.fonts && document.fonts.addEventListener) document.fonts.addEventListener('loadingdone', check);
    document.addEventListener('load', check, true); // pictures (load events don't bubble)
  }

  // Taps: left third back, right third forward (mirrored for right-to-left books), middle: menu.
  var swipedAt = -1e9;
  document.addEventListener('click', function (e) {
    var a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
    if (a) {
      e.preventDefault();
      var href = a.getAttribute('href');
      if (/^[a-z][a-z0-9+.-]*:/i.test(href) && a.href.indexOf(location.origin) !== 0) {
        post({ type: 'external', href: a.href });
      } else if (a.pathname === location.pathname && a.hash) {
        show(target(a.hash));
      } else {
        post({ type: 'link', href: a.pathname.replace(/^\//, '') + a.hash });
      }
      return;
    }
    // A swipe can be followed by a click from the same touch; ignore only that one.
    if (performance.now() - swipedAt < 500) return;
    var sel = window.getSelection();
    if (sel && !sel.isCollapsed) return;
    var x = e.clientX / viewWidth();
    var forward = rtl ? x < 0.3 : x > 0.7;
    var back = rtl ? x > 0.7 : x < 0.3;
    if (forward) next();
    else if (back) prev();
    else post({ type: 'menu' });
  });

  // Clicking an edge quickly several times turns several pages; without this the second click
  // would select a word, and taps are ignored while text is selected.
  document.addEventListener('mousedown', function (e) {
    if (e.detail < 2) return;
    var x = e.clientX / viewWidth();
    if (x < 0.3 || x > 0.7) e.preventDefault();
  });

  var touchX = null;
  document.addEventListener('touchstart', function (e) {
    touchX = e.touches.length === 1 ? e.touches[0].clientX : null;
  }, { passive: true });
  document.addEventListener('touchend', function (e) {
    if (touchX === null) return;
    var dx = e.changedTouches[0].clientX - touchX;
    touchX = null;
    if (Math.abs(dx) < 50) return;
    var sel = window.getSelection();
    if (sel && !sel.isCollapsed) return;
    swipedAt = performance.now();
    if ((dx < 0) !== rtl) next();
    else prev();
  }, { passive: true });

  document.addEventListener('keydown', function (e) {
    var k = e.key;
    if (k === 'ArrowRight') { rtl ? prev() : next(); }
    else if (k === 'ArrowLeft') { rtl ? next() : prev(); }
    else if (k === 'PageDown' || k === ' ' || k === 'ArrowDown') { next(); }
    else if (k === 'PageUp' || k === 'ArrowUp') { prev(); }
    else return;
    e.preventDefault();
  });

  // A screen reader moving through the text scrolls the page itself; follow it.
  // Scrolling the page script didn't ask for (screen readers moving through the text, or a web
  // view that pans by touch anyway): settle on the nearest whole page.
  window.addEventListener('scroll', function () {
    if (!width) return;
    var x = Math.abs(window.scrollX);
    var n = Math.max(0, Math.min(pages - 1, Math.round(x / width)));
    if (Math.abs(x - n * width) > 1) {
      show(n);
    } else if (n !== page) {
      page = n;
      report('page');
    }
  }, { passive: true });

  // The app loading the same chapter with another fragment is a jump within the page.
  window.addEventListener('hashchange', function () {
    if (started) show(target(location.hash));
  });

  window.addEventListener('resize', function () {
    if (started) relayout();
  });

  // New settings: fetch only the settings stylesheet again (the core serves the new values),
  // then lay out again at the same place. No chapter reload.
  // The core counts settings changes and put the count at load time into the link; one call
  // follows each change, so the next count is ours plus one and matches what the core serves.
  function restyle() {
    var link = document.querySelector('link[href^="/__reader/settings.css"]');
    if (!link) return;
    var p = progression();
    var m = /[?&]v=(\d+)/.exec(link.getAttribute('href'));
    var version = (m ? parseInt(m[1], 10) : 0) + 1;
    var fresh = link.cloneNode();
    fresh.href = '/__reader/settings.css?v=' + version;
    fresh.onload = function () {
      link.remove();
      measure();
      show(Math.floor(p * pages + 1e-6));
    };
    link.after(fresh);
  }

  window.reader = {
    next: next,
    prev: prev,
    restyle: restyle,
    goTo: function (p) { show(Math.floor(p * pages + 1e-6)); },
    state: function () { return JSON.stringify({ page: page, pages: pages, progression: progression() }); }
  };

  // Lay out once the fonts are there, so the first page doesn't jump.
  function begin() {
    if (document.fonts && document.fonts.ready) document.fonts.ready.then(start, start);
    else start();
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', begin);
  else begin();
})();
