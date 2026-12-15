/* The reader script, shared by every platform. Served by the core as /__reader/reader.js and
   linked into each chapter.

   Battery rule: no timers, no polling, no animation loops. The script only runs when something
   happens (a tap, a key, a resize, a font or picture arriving), and a still page costs nothing.

   Messages to the platform app (JSON strings):
     {type:"ready"|"page", page, pages, progression, ms}   page shown (progression = page/pages)
     {type:"boundary", dir:"next"|"prev"}                  turn past the chapter's first/last page
     {type:"menu"}                                         tap in the middle of the page
     {type:"link", href}                                   link to another file of the book (also
                                                           Back after a jump: href ends in #rp=…)
     {type:"external", href}                               link out of the book (ask before opening)
     {type:"annotations", op, …}    a highlight, note or bookmark changed: pass the whole message
                                    to the core (rc_annotations) and the answer to
                                    reader.annotations(answer)
     {type:"goto", spine, progression}                     open another chapter (from the notes list)
     {type:"copy", text}                                   put text on the clipboard
     {type:"panel", open}           the note editor or notes list opened or closed: while open,
                                    keys belong to the page (don't turn pages on Space or arrows)
   Commands from the app: reader.next(), reader.prev(), reader.goTo(progression), reader.state(),
   reader.restyle() after each settings change in the core, reader.annotations(answer) after
   "ready" (with the core's answer to {"op":"list"}) and after each annotations message,
   reader.notebook() to show the notes list, reader.bookmark() to add or remove a bookmark.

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
    updateRibbon();
    post({ type: type, page: page, pages: pages, progression: progression(), ms: Math.round(performance.now()) });
  }

  function show(n, type) {
    if (type !== 'ready' && n !== page && typeof clearHit === 'function' && !(findHold && Date.now() < findHold)) clearHit();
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

  // ---- Back after a jump, and footnotes in a pop-up ----

  var backStack = [];      // pages in this chapter to go back to
  var backAway = null;     // {href} of the place in another chapter to go back to
  var backBtn = null;
  var turnsSinceJump = 0;
  var OPS = 'http://www.idpf.org/2007/ops';

  // Follows a link inside the book, remembering where the reader was so Back can return.
  function follow(a) {
    if (a.pathname === location.pathname && a.hash) {
      backStack.push(page);
      backAway = null;
      show(target(a.hash));
      showBack();
    } else {
      try {
        sessionStorage.setItem('r-back', JSON.stringify({ href: location.pathname.replace(/^\//, '') + '#rp=' + progression(), at: Date.now() }));
      } catch (err) { /* storage off: no Back, the link still works */ }
      post({ type: 'link', href: a.pathname.replace(/^\//, '') + a.hash });
    }
  }

  function showBack() {
    turnsSinceJump = 0;
    if (!backBtn) {
      backBtn = el('div', 'r-ui r-back');
      backBtn.setAttribute('data-r-ui', '');
      backBtn.appendChild(button('\u2190 Back', 'r-btn r-primary', goBack, 'Back to where you were'));
      root.appendChild(backBtn);
    }
    backBtn.style.display = '';
  }

  function hideBack() {
    if (backBtn) backBtn.style.display = 'none';
    backStack = [];
    backAway = null;
  }

  function goBack() {
    if (backStack.length) {
      show(backStack.pop());
      if (!backStack.length) hideBack();
    } else if (backAway) {
      var href = backAway.href;
      hideBack();
      post({ type: 'link', href: href });
    } else {
      hideBack();
    }
  }

  // Back stays for a few page turns after a jump, then goes away by itself.
  function turned() {
    if (backBtn && backBtn.style.display !== 'none' && ++turnsSinceJump > 3) hideBack();
  }

  // Arrived here by a link from another chapter: offer the way back.
  function arrived() {
    var raw = null;
    try { raw = sessionStorage.getItem('r-back'); sessionStorage.removeItem('r-back'); } catch (err) { return; }
    if (!raw) return;
    var b;
    try { b = JSON.parse(raw); } catch (err) { return; }
    if (!b || !b.href || Date.now() - b.at > 30000) return;
    backAway = { href: b.href };
    showBack();
  }

  function epubType(n) {
    return ((n.getAttributeNS && n.getAttributeNS(OPS, 'type')) || n.getAttribute('epub:type') || '') + ' ' + (n.getAttribute('role') || '');
  }

  // A link to a footnote: marked as one, or a short number or sign set as a superscript.
  function noteRef(a) {
    if (!a.hash) return false;
    if (/noteref/.test(epubType(a))) return true;
    var t = a.textContent.replace(/\s+/g, '');
    if (!t || t.length > 5 || !/^[\[(]?([0-9]{1,3}|[a-z]|[*\u2020\u2021\u00a7]{1,3})[\])]?$/i.test(t)) return false;
    return !!(a.closest('sup') || a.querySelector('sup') || /^(super|sup)/.test(getComputedStyle(a).verticalAlign));
  }

  // The note's text: the block the link points to, without its links back to the text.
  function noteText(doc, id, refId) {
    var t = doc.getElementById(id) || (doc.getElementsByName ? doc.getElementsByName(id)[0] : null);
    if (!t) return null;
    var block = /^(aside|li|p|div|dd|dt|section|blockquote|td|footer)$/i.test(t.localName) ? t
      : (t.closest('aside,li,p,div,dd,section,td') || t);
    var c = block.cloneNode(true);
    var links = c.querySelectorAll('a');
    for (var i = 0; i < links.length; i++) {
      var l = links[i];
      var h = l.getAttribute('href') || '';
      var txt = l.textContent.replace(/\s+/g, '');
      if (/backlink/.test(epubType(l)) || /^[\u21a9\u2191\u21b5\u2934\u23ce^]+\ufe0e?$/.test(txt) || (refId && h.indexOf('#' + refId) >= 0 && !/[0-9]/.test(txt))) l.remove();
    }
    var parts = [];
    var blocks = c.querySelectorAll('p,li,dd,blockquote');
    if (blocks.length) { for (var j = 0; j < blocks.length; j++) parts.push(blocks[j].textContent); }
    else parts.push(c.textContent);
    parts = parts.map(function (x) { return x.replace(/\s+/g, ' ').trim(); }).filter(Boolean);
    return parts.length ? parts : null;
  }

  function openFootnote(a) {
    var id = decodeURIComponent(a.hash.slice(1));
    var refId = a.id || (a.parentElement && a.parentElement.id) || '';
    var fallback = function () { follow(a); };
    var present = function (parts) {
      if (!parts) { fallback(); return; }
      var p = openPanel('foot', 'Footnote');
      p.appendChild(el('h2', 'r-title', 'Note ' + a.textContent.replace(/\s+/g, '').replace(/^[\[(]|[\])]$/g, '')));
      for (var i = 0; i < parts.length && i < 40; i++) p.appendChild(el('p', 'r-foot', parts[i]));
      var row = el('div', 'r-row');
      row.appendChild(button('Go to note', 'r-btn', function () { closePanel(); follow(a); }));
      row.appendChild(button('Close', 'r-btn r-primary', closePanel));
      p.appendChild(row);
      var first = row.lastChild;
      if (first && first.focus) first.focus();
    };
    if (a.pathname === location.pathname) { present(noteText(document, id, refId)); return; }
    if (!window.fetch || !window.DOMParser) { fallback(); return; }
    fetch(a.href.split('#')[0]).then(function (r) { return r.ok ? r.text() : Promise.reject(); }).then(function (text) {
      var parser = new DOMParser();
      var doc = parser.parseFromString(text, 'application/xhtml+xml');
      if (doc.getElementsByTagName('parsererror').length) doc = parser.parseFromString(text, 'text/html');
      present(noteText(doc, id, refId));
    }).catch(fallback);
  }

  function next() {
    hideBar();
    turned();
    if (page < pages - 1) { show(page + 1); if (!touch) animateTurn(1); }
    else if (!swap('next')) post({ type: 'boundary', dir: 'next' });
  }

  function prev() {
    hideBar();
    turned();
    if (page > 0) { show(page - 1); if (!touch) animateTurn(-1); }
    else if (!swap('prev')) post({ type: 'boundary', dir: 'prev' });
  }

  function relayout() {
    var p = progression();
    measure();
    show(Math.floor(p * pages + 1e-6));
    placeBookmarks();
  }

  function start() {
    if (started) return;
    started = true;
    applyPublisher();
    measure();
    var hit = pendingHit();
    show(hit >= 0 ? hit : target(location.hash), 'ready');
    arrived();
    aloudArrived();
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
    prefetch('next');
    prefetch('prev');
  }

  // ---- Turning into the next or previous chapter without reloading ----
  // The core names each chapter's neighbours in <meta name="reader-next|prev">. They are read
  // ahead (one request each, once), and at the chapter's edge the page takes the neighbour's
  // text and styles in place: no blank page, no new layout of the reader. The app hears
  // {type:"boundary", dir, swapped:true} and then "ready" for the new chapter.
  var near = { next: null, prev: null };

  function neighbour(dir) {
    var m = document.querySelector('meta[name="reader-' + dir + '"]');
    return m ? m.getAttribute('content') : null;
  }

  function prefetch(dir) {
    var url = neighbour(dir);
    if (!url || !window.fetch || !window.DOMParser || !window.history || !history.replaceState) return;
    if (near[dir] && near[dir].url === url) return;
    var entry = { url: url, doc: null };
    near[dir] = entry;
    fetch(url).then(function (r) { return r.ok ? r.text() : Promise.reject(); }).then(function (text) {
      var parser = new DOMParser();
      var doc = parser.parseFromString(text, 'application/xhtml+xml');
      if (doc.getElementsByTagName('parsererror').length) doc = parser.parseFromString(text, 'text/html');
      if (doc.body) entry.doc = doc;
    }).catch(function () {});
  }

  function ownStyle(n) {
    return /\/__reader\//.test(n.getAttribute('href') || '');
  }

  function swap(dir) {
    var e = near[dir];
    if (!e || !e.doc || panel || !document.body) return false;
    var doc = e.doc, head = document.head, body = document.body;
    // The address first, so the new text's pictures and styles are found from the new chapter.
    history.replaceState(null, '', e.url + (dir === 'next' ? '#rp=0' : '#rp=end'));

    // Styles: the book's own change, ours stay. A sheet both chapters use is kept as it is
    // (no reload, no unstyled moment).
    var wanted = {};
    var newSheets = doc.head ? doc.head.querySelectorAll('link[rel~="stylesheet"], style') : [];
    for (var i = 0; i < newSheets.length; i++) {
      if (newSheets[i].localName === 'link' && !ownStyle(newSheets[i])) wanted[new URL(newSheets[i].getAttribute('href'), location.href).href] = true;
    }
    var have = {};
    var old = head.querySelectorAll('link[rel~="stylesheet"], style');
    for (i = 0; i < old.length; i++) {
      var n = old[i];
      if (n.localName === 'link' && ownStyle(n)) continue;
      if (n.localName === 'link' && wanted[n.href]) { have[n.href] = true; continue; }
      n.parentNode.removeChild(n);
    }
    var settings = head.querySelector('link[href*="/__reader/settings.css"]');
    for (i = 0; i < newSheets.length; i++) {
      var s2 = newSheets[i];
      if (s2.localName === 'link' && (ownStyle(s2) || have[new URL(s2.getAttribute('href'), location.href).href])) continue;
      head.insertBefore(document.importNode(s2, true), settings);
    }
    // The new chapter's neighbours.
    ['prev', 'next'].forEach(function (d) {
      var mine = head.querySelector('meta[name="reader-' + d + '"]');
      var theirs = doc.querySelector('meta[name="reader-' + d + '"]');
      if (mine) mine.parentNode.removeChild(mine);
      if (theirs) head.appendChild(document.importNode(theirs, true));
    });
    if (doc.title) document.title = doc.title;
    ['lang', 'dir', 'class'].forEach(function (a) {
      var v = doc.documentElement.getAttribute(a);
      if (v === null) root.removeAttribute(a); else root.setAttribute(a, v);
    });

    // The text: everything but the reader's own pieces is replaced.
    var keep = [];
    var kids = Array.prototype.slice.call(body.childNodes);
    for (i = 0; i < kids.length; i++) {
      var k = kids[i];
      if (k === marker || k === ribbon || k === backBtn || k === bar || (k.nodeType === 1 && k.hasAttribute('data-r-ui'))) keep.push(k);
      else body.removeChild(k);
    }
    var nb = doc.body;
    ['class', 'dir', 'lang'].forEach(function (a) {
      var v = nb.getAttribute(a);
      if (v === null) body.removeAttribute(a); else body.setAttribute(a, v);
    });
    var first = keep[0] || null;
    var src = nb.childNodes;
    for (i = 0; i < src.length; i++) {
      if (src[i].nodeType === 1 && src[i].localName === 'script') continue;
      body.insertBefore(document.importNode(src[i], true), first);
    }

    // A new chapter: nothing of the old one's place, marks or way back remains.
    hideBar();
    backStack = [];
    hideBack();
    bookmarkPages = {};
    ann.items = [];
    near = { next: null, prev: null };
    applyPublisher();
    measure();
    post({ type: 'boundary', dir: dir, swapped: true });
    show(dir === 'next' ? 0 : pages - 1, 'ready');
    aloudArrived();
    if (!touch) animateTurn(dir === 'next' ? 1 : -1);
    prefetch('next');
    prefetch('prev');
    return true;
  }

  // Taps: left third back, right third forward (mirrored for right-to-left books), middle: menu.
  var swipedAt = -1e9;
  document.addEventListener('click', function (e) {
    if (ui(e.target) || panel) return;
    var a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
    if (a) {
      e.preventDefault();
      var href = a.getAttribute('href');
      if (/^[a-z][a-z0-9+.-]*:/i.test(href) && a.href.indexOf(location.origin) !== 0) {
        post({ type: 'external', href: a.href });
      } else if (noteRef(a)) {
        openFootnote(a);
      } else {
        follow(a);
      }
      return;
    }
    // A swipe can be followed by a click from the same touch; ignore only that one.
    if (performance.now() - swipedAt < 500) return;
    var sel = window.getSelection();
    if (sel && !sel.isCollapsed) return;
    // A tap closes the colour bar first; a tap on a highlight opens the bar for it.
    if (bar && bar.style.display !== 'none') { hideBar(); return; }
    var mark = e.target && e.target.closest ? e.target.closest('mark[data-ann]') : null;
    if (mark) {
      var id = mark.getAttribute('data-ann');
      var rects = [];
      var marks = document.querySelectorAll('mark[data-ann="' + id + '"]');
      for (var i = 0; i < marks.length; i++) {
        var rs = marks[i].getClientRects();
        for (var j = 0; j < rs.length; j++) rects.push(rs[j]);
      }
      showBar(rects, id);
      return;
    }
    var z = zone(e.clientX);
    if (z > 0) next();
    else if (z < 0) prev();
    else post({ type: 'menu' });
  });

  // Where a click turns the page: 1 forward, -1 back, 0 neither (menu). With margins wide enough
  // to aim at (desktops, tablets across): only the margins beside the text, so a click or
  // double-click on the text itself can select words instead of turning pages. Narrow screens:
  // the outer thirds. Decided by the layout alone: web views don't all say which pointer it was
  // (WebView2 reported clicks in a test as not coming from a mouse).
  function zone(clientX) {
    var w = viewWidth(), lo = 0.3 * w, hi = 0.7 * w;
    var cs = getComputedStyle(root);
    var left = parseFloat(cs.paddingLeft) || 0, right = parseFloat(cs.paddingRight) || 0;
    if (left >= 48 && right >= 48) { lo = left; hi = w - right; }
    var forward = rtl ? clientX < lo : clientX > hi;
    var back = rtl ? clientX > hi : clientX < lo;
    return forward ? 1 : back ? -1 : 0;
  }

  // Clicking an edge quickly several times turns several pages; without this the second click
  // would select a word there, and taps are ignored while text is selected.
  document.addEventListener('mousedown', function (e) {
    if (e.detail < 2) return;
    if (zone(e.clientX) !== 0) e.preventDefault();
  });

  // ---- Turning pages: animation, swipes that follow the finger, wheel and trackpad ----
  // The page moves by a CSS transform on <body> that the browser animates on its own (no timers,
  // no animation loop). The place itself is still the scroll position, so everything else
  // (highlights, bookmarks, screen readers) sees whole pages only.

  var reduceMotion = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  var EASE = 'cubic-bezier(0.2, 0.7, 0.2, 1)';

  function slideFrom(offset, ms, fade) {
    var b = document.body;
    if (!b) return;
    if (reduceMotion) { b.style.transition = ''; b.style.transform = ''; b.style.opacity = ''; return; }
    b.style.transition = 'none';
    b.style.transform = offset ? 'translate3d(' + offset + 'px,0,0)' : '';
    if (fade) b.style.opacity = '0.35';
    void b.offsetWidth; // start from there
    b.style.transition = 'transform ' + ms + 'ms ' + EASE + ', opacity ' + ms + 'ms ' + EASE;
    b.style.transform = '';
    b.style.opacity = '';
  }
  document.addEventListener('transitionend', function (e) {
    if (e.target === document.body && e.propertyName === 'transform') document.body.style.transition = '';
  });

  // A page turned by a tap, click, key or wheel: the new page slides in a little and fades up.
  function animateTurn(dir) {
    slideFrom((rtl ? -dir : dir) * Math.min(width * 0.12, 80), 150, false);
  }

  var touch = null; // {x, y, t, dx, dragging}
  document.addEventListener('touchstart', function (e) {
    if (ui(e.target) || panel || e.touches.length !== 1) { touch = null; return; }
    var p = e.touches[0];
    touch = { x: p.clientX, y: p.clientY, t: performance.now(), dx: 0, dragging: false };
  }, { passive: true });
  document.addEventListener('touchmove', function (e) {
    if (!touch || e.touches.length !== 1) return;
    var p = e.touches[0];
    var dx = p.clientX - touch.x, dy = p.clientY - touch.y;
    if (!touch.dragging) {
      var sel = window.getSelection();
      if ((sel && !sel.isCollapsed) || Math.abs(dx) < 8 || Math.abs(dx) < Math.abs(dy)) return;
      touch.dragging = true;
      hideBar();
    }
    e.preventDefault(); // the page script moves the page, not the web view
    // Past the chapter's first or last page the page gives a little, like a rubber band.
    var forward = (dx < 0) !== rtl;
    var edge = forward ? page >= pages - 1 : page <= 0;
    touch.dx = edge ? dx / 3 : dx;
    var b = document.body;
    b.style.transition = 'none';
    b.style.transform = 'translate3d(' + touch.dx + 'px,0,0)';
  }, { passive: false });
  function endTouch() {
    if (!touch) return;
    var t = touch;
    touch = null;
    if (!t.dragging) return;
    swipedAt = performance.now();
    var dx = t.dx, speed = Math.abs(dx) / Math.max(1, performance.now() - t.t);
    var forward = (dx < 0) !== rtl;
    var far = Math.abs(dx) > Math.min(80, width * 0.18) || (Math.abs(dx) > 24 && speed > 0.45);
    var edge = forward ? page >= pages - 1 : page <= 0;
    if (!far || edge) {
      slideFrom(dx, 200, false); // back to where it was
      if (far && edge && !swap(forward ? 'next' : 'prev')) post({ type: 'boundary', dir: forward ? 'next' : 'prev' });
      return;
    }
    hideBar();
    turned();
    var dir = forward ? 1 : -1;
    show(page + dir);
    // The new page continues from where the finger left the old one.
    slideFrom(dx + (rtl ? -dir : dir) * width, 220, false);
  }
  document.addEventListener('touchend', endTouch, { passive: true });
  document.addEventListener('touchcancel', endTouch, { passive: true });

  // Mouse wheel and trackpad: one page per gesture. A gesture ends after a short pause, so a
  // trackpad's coasting never turns several pages.
  var wheel = { sum: 0, last: 0, used: false };
  document.addEventListener('wheel', function (e) {
    if (ui(e.target) || panel || e.ctrlKey) return; // ctrl+wheel is zoom
    e.preventDefault();
    var now = performance.now();
    if (now - wheel.last > 220) { wheel.sum = 0; wheel.used = false; }
    wheel.last = now;
    if (wheel.used) return;
    var d = Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY;
    if (e.deltaMode === 1) d *= 30; else if (e.deltaMode === 2) d *= width;
    wheel.sum += d;
    if (Math.abs(wheel.sum) < 40) return;
    wheel.used = true;
    if (wheel.sum > 0) next(); else prev();
  }, { passive: false });

  document.addEventListener('keydown', function (e) {
    if (panel) {
      if (e.key === 'Escape') { e.preventDefault(); closePanel(); }
      else if (panel.rStep && (e.metaKey || e.ctrlKey) && !e.altKey && (e.key === '+' || e.key === '=' || e.key === '-')) { e.preventDefault(); panel.rStep(e.key === '-' ? -1 : 1); }
      return;
    }
    if (ui(e.target)) return;
    if ((e.metaKey || e.ctrlKey) && !e.altKey && (e.key === 'f' || e.key === 'F')) { e.preventDefault(); search(); return; }
    if ((e.metaKey || e.ctrlKey) && !e.altKey && (e.key === '+' || e.key === '=' || e.key === '-')) { e.preventDefault(); textSize(e.key === '-' ? -1 : 1); return; }
    if (e.key === 'Escape' && bar && bar.style.display !== 'none') { hideBar(); return; }
    if (e.key === 'Backspace' && backBtn && backBtn.style.display !== 'none') { e.preventDefault(); goBack(); return; }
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

  // New settings: fetch only the settings stylesheet again (the core serves the current
  // values; the number only makes each address new), then lay out again at the same place.
  // No chapter reload. Quick changes overlap: only the newest sheet stays.
  var styleVersion = 0;
  var styleNewest = null;
  function restyle() {
    var links = document.querySelectorAll('link[href^="/__reader/settings.css"]');
    if (!links.length) return;
    var link = links[links.length - 1];
    var p = progression();
    var m = /[?&]v=(\d+)/.exec(link.getAttribute('href'));
    styleVersion = Math.max(styleVersion, m ? parseInt(m[1], 10) : 0) + 1;
    var fresh = link.cloneNode();
    fresh.href = '/__reader/settings.css?v=' + styleVersion;
    styleNewest = fresh;
    fresh.onload = function () {
      if (fresh !== styleNewest) { fresh.remove(); return; }
      Array.prototype.forEach.call(document.querySelectorAll('link[href^="/__reader/settings.css"]'), function (l) {
        if (l !== fresh) l.remove();
      });
      applyPublisher();
      measure();
      show(Math.floor(p * pages + 1e-6));
      placeBookmarks();
    };
    link.after(fresh);
  }

  // ---- Highlights, notes and bookmarks (docs/ANNOTATIONS.md) ----
  // The app passes every {type:"annotations"} message to the core as it is and hands the answer
  // back with reader.annotations(answer). Places in the text are counted in UTF-16 units over
  // all text under <body>, so fonts, themes and screen sizes never move a highlight.

  var XHTML = 'http://www.w3.org/1999/xhtml';
  var NAMES = { yellow: 'Yellow', green: 'Green', blue: 'Blue', pink: 'Pink', purple: 'Purple', orange: 'Orange' };
  var MAX_QUOTE = 2000;
  var ann = { items: [], colors: ['yellow', 'green', 'blue', 'pink', 'purple', 'orange'], spine: -1 };
  var bar = null;          // the colour bar over a selection or a highlight
  var barFor = null;       // id of the highlight the bar is for; null for a new selection
  var barPress = false;    // a press on the bar is under way (it must not drop the selection)
  var panel = null;        // the note editor or the notes list
  var panelBack = null;    // where the focus goes back to when the panel closes
  var ribbon = null;       // shows that this page has a bookmark
  var lastSel = null;      // {start, end} of the last selection
  var lastColor = 'yellow';
  var noteAfterAdd = false;
  var bookmarkPages = {};  // page -> bookmark id
  var copied = false;
  // The notes panel's "Save…" row (Markdown, CSV, JSON) is open.
  var savingOpen = false;
  var mouseDown = false;

  function el(tag, cls, text) {
    var e = document.createElementNS(XHTML, tag);
    if (cls) e.className = cls;
    if (text) e.textContent = text;
    return e;
  }

  function button(label, cls, act, aria) {
    var b = el('button', cls, label);
    b.type = 'button';
    if (aria) { b.setAttribute('aria-label', aria); b.title = aria; }
    b.addEventListener('click', function (e) {
      e.preventDefault();
      e.stopPropagation();
      barPress = false;
      act();
    });
    return b;
  }

  function ui(t) {
    return !!(t && t.closest && t.closest('[data-r-ui]'));
  }

  function bodyText() {
    return document.body ? document.body.textContent : '';
  }

  function textNodes() {
    var out = [];
    if (!document.body) return out;
    var w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, null);
    for (var n = w.nextNode(); n; n = w.nextNode()) out.push(n);
    return out;
  }

  // A range boundary as a place in the chapter's text.
  function offsetOf(node, offset) {
    var r = document.createRange();
    r.setStart(document.body, 0);
    r.setEnd(node, offset);
    return r.toString().length;
  }

  function rangeAt(start, end) {
    var nodes = textNodes();
    var pos = 0;
    var r = document.createRange();
    var started = false;
    for (var i = 0; i < nodes.length; i++) {
      var len = nodes[i].data.length;
      if (!started && start <= pos + len) { r.setStart(nodes[i], start - pos); started = true; }
      if (started && end <= pos + len) { r.setEnd(nodes[i], end - pos); return r; }
      pos += len;
    }
    return null;
  }

  function pageOfRect(r) {
    var x = rtl ? (viewWidth() - r.right) - window.scrollX : r.left + window.scrollX;
    return Math.max(0, Math.min(pages - 1, Math.floor(Math.abs(x) / width)));
  }

  function pageOfOffset(start, fallback) {
    var r = rangeAt(start, start + 1);
    var rects = r ? r.getClientRects() : [];
    return rects.length ? pageOfRect(rects[0]) : Math.floor(fallback * pages + 1e-6);
  }

  // Where a highlight is now: its place if the text there is still the quote, else the best
  // match of the quote and its context (the book file changed), else null.
  function locate(a, text) {
    if (text.slice(a.start, a.end) === a.quote) return [a.start, a.end];
    if (!a.quote) return null;
    var best = -1;
    var bestScore = -1e9;
    for (var i = text.indexOf(a.quote); i >= 0; i = text.indexOf(a.quote, i + 1)) {
      var score = (a.before && text.slice(Math.max(0, i - a.before.length), i) === a.before ? 2 : 0) +
        (a.after && text.substr(i + a.quote.length, a.after.length) === a.after ? 2 : 0) -
        Math.abs(i - a.start) / (text.length + 1);
      if (score > bestScore) { best = i; bestScore = score; }
    }
    return best >= 0 ? [best, best + a.quote.length] : null;
  }

  function wrap(range, a) {
    var nodes = textNodes();
    var sc = range.startContainer, so = range.startOffset, ec = range.endContainer, eo = range.endOffset;
    var inside = false;
    for (var i = 0; i < nodes.length; i++) {
      var n = nodes[i];
      if (n === sc) inside = true;
      if (!inside) continue;
      var s = n === sc ? so : 0;
      var e = n === ec ? eo : n.data.length;
      var p = n.parentNode;
      if (e > s && /\S/.test(n.data.slice(s, e)) && p && !(p.closest && p.closest('svg, math, script, style, title'))) {
        var mid = s > 0 ? n.splitText(s) : n;
        if (e - s < mid.data.length) mid.splitText(e - s);
        var m = el('mark', 'r-hl r-c-' + a.color + (a.note ? ' r-has-note' : ''));
        m.setAttribute('data-ann', a.id);
        if (a.note) m.title = a.note;
        mid.parentNode.insertBefore(m, mid);
        m.appendChild(mid);
      }
      if (n === ec) break;
    }
  }

  function clearMarks() {
    var ms = document.querySelectorAll('mark[data-ann]');
    var parents = [];
    for (var i = 0; i < ms.length; i++) {
      var m = ms[i];
      var p = m.parentNode;
      while (m.firstChild) p.insertBefore(m.firstChild, m);
      p.removeChild(m);
      parents.push(p);
    }
    for (var j = 0; j < parents.length; j++) parents[j].normalize();
  }

  function here(a) {
    return a.spine === ann.spine && !a.deleted;
  }

  function render() {
    clearMarks();
    var text = bodyText();
    ann.items.forEach(function (a) {
      a.lost = false;
      if (!here(a) || a.bookmark) return;
      var at = locate(a, text);
      if (!at) { a.lost = true; return; }
      if (at[0] !== a.start || at[1] !== a.end) {
        a.start = at[0];
        a.end = at[1];
        post({ type: 'annotations', op: 'moved', id: a.id, start: at[0], end: at[1] });
      }
      var r = rangeAt(at[0], at[1]);
      if (r) wrap(r, a);
    });
    placeBookmarks();
  }

  function placeBookmarks() {
    bookmarkPages = {};
    ann.items.forEach(function (a) {
      if (here(a) && a.bookmark) bookmarkPages[pageOfOffset(a.start, a.progression)] = a.id;
    });
    updateRibbon();
  }

  function updateRibbon() {
    if (!document.body) return;
    var on = bookmarkPages.hasOwnProperty(page);
    if (on && !ribbon) {
      ribbon = el('div', 'r-ribbon');
      ribbon.setAttribute('data-r-ui', '');
      ribbon.setAttribute('role', 'img');
      ribbon.setAttribute('aria-label', 'This page has a bookmark');
      root.appendChild(ribbon);
    }
    if (ribbon) ribbon.style.display = on ? 'block' : 'none';
  }

  // The first character on the page shown, for a bookmark.
  function firstOffsetOnPage() {
    var cs = getComputedStyle(root);
    var x = rtl ? viewWidth() - parseFloat(cs.paddingRight) - 4 : parseFloat(cs.paddingLeft) + 4;
    var top = parseFloat(cs.paddingTop) || 0;
    for (var y = top + 4; y < window.innerHeight - top; y += 12) {
      var r = null;
      if (document.caretRangeFromPoint) r = document.caretRangeFromPoint(x, y);
      else if (document.caretPositionFromPoint) {
        var c = document.caretPositionFromPoint(x, y);
        if (c) { r = document.createRange(); r.setStart(c.offsetNode, c.offset); }
      }
      if (r && document.body.contains(r.startContainer) && r.startContainer.nodeType === 3) {
        return offsetOf(r.startContainer, r.startOffset);
      }
    }
    return Math.floor(progression() * bodyText().length);
  }

  function bookmark() {
    closePanel();
    if (bookmarkPages.hasOwnProperty(page)) {
      post({ type: 'annotations', op: 'delete', id: bookmarkPages[page] });
      return;
    }
    var start = firstOffsetOnPage();
    var quote = bodyText().substr(start, 160).replace(/\s+/g, ' ').trim().slice(0, 100);
    post({ type: 'annotations', op: 'bookmark', start: start, end: start, progression: progression(), quote: quote });
  }

  // The selection as places in the text, without spaces at either end; null if there is none.
  function selection() {
    var sel = window.getSelection();
    if (!sel || sel.isCollapsed || !sel.rangeCount || !document.body) return null;
    var r = sel.getRangeAt(0);
    if (!document.body.contains(r.commonAncestorContainer) && r.commonAncestorContainer !== document.body) return null;
    var start = offsetOf(r.startContainer, r.startOffset);
    var end = offsetOf(r.endContainer, r.endOffset);
    var t = bodyText();
    while (start < end && /\s/.test(t.charAt(start))) start++;
    while (end > start && /\s/.test(t.charAt(end - 1))) end--;
    if (end <= start) return null;
    // Whole words: a drag that stops inside a word takes the rest of it.
    var word = /[\p{L}\p{N}\p{M}'’-]/u;
    while (start > 0 && word.test(t.charAt(start - 1)) && word.test(t.charAt(start))) start--;
    while (end < t.length && word.test(t.charAt(end)) && word.test(t.charAt(end - 1))) end++;
    return { start: start, end: Math.min(end, start + MAX_QUOTE) };
  }

  function add(color, withNote) {
    var s = selection() || lastSel;
    if (!s) return;
    var t = bodyText();
    var r = rangeAt(s.start, s.end);
    var rects = r ? r.getClientRects() : [];
    var p = rects.length ? pageOfRect(rects[0]) / pages : progression();
    lastColor = color;
    noteAfterAdd = withNote;
    post({
      type: 'annotations', op: 'add', start: s.start, end: s.end, progression: p,
      quote: t.slice(s.start, s.end), before: t.slice(Math.max(0, s.start - 32), s.start),
      after: t.slice(s.end, s.end + 32), color: color, note: ''
    });
    var sel = window.getSelection();
    if (sel) sel.removeAllRanges();
    hideBar();
  }

  function find(id) {
    for (var i = 0; i < ann.items.length; i++) if (ann.items[i].id === id) return ann.items[i];
    return null;
  }

  function hideBar() {
    if (bar) bar.style.display = 'none';
    barFor = null;
  }

  // The bar: colours, Note, and Delete for a highlight already made.
  function showBar(rects, id) {
    if (!rects || !rects.length) return;
    if (!bar) {
      bar = el('div', 'r-ui r-bar');
      bar.setAttribute('data-r-ui', '');
      bar.setAttribute('role', 'toolbar');
      bar.addEventListener('mousedown', function (e) { barPress = true; e.preventDefault(); });
      bar.addEventListener('touchstart', function () { barPress = true; }, { passive: true });
      root.appendChild(bar);
    }
    barFor = id;
    var a = id ? find(id) : null;
    bar.textContent = '';
    bar.setAttribute('aria-label', a ? 'Highlight' : 'Highlight the selected text');
    ann.colors.forEach(function (c) {
      var current = a && a.color === c;
      var b = button(current ? '✓' : '', 'r-swatch r-c-' + c, function () {
        if (a) { lastColor = c; post({ type: 'annotations', op: 'color', id: a.id, color: c }); hideBar(); }
        else add(c, false);
      }, (NAMES[c] || c) + ' highlight');
      if (a) b.setAttribute('aria-pressed', current ? 'true' : 'false');
      bar.appendChild(b);
    });
    bar.appendChild(button(a && a.note ? 'Edit note' : 'Note', 'r-btn', function () {
      if (a) { hideBar(); openNote(a.id); } else add(lastColor, true);
    }));
    // Look Up for a word or a few: the app shows the system dictionary, or answers with
    // reader.lookupResults from the dictionaries the person added.
    var s = a ? null : (selection() || lastSel);
    var words = a ? a.quote : (s ? bodyText().slice(s.start, s.end) : '');
    words = (words || '').replace(/\s+/g, ' ').trim();
    if (words && words.length <= 64 && words.split(' ').length <= 4) {
      if (!a) {
        bar.appendChild(button('Read from Here', 'r-btn', function () {
          aloud.list = sentences();
          var from = firstSentence(aloud.list);
          hideBar();
          speakAt(from);
        }, 'Read aloud from here'));
      }
      bar.appendChild(button('Look Up', 'r-btn', function () {
        hideBar();
        lookingUp = words;
        post({ type: 'lookup', text: words });
      }, 'Look up \u201c' + words + '\u201d in a dictionary'));
    }
    if (a) {
      bar.appendChild(button('Delete', 'r-btn', function () {
        hideBar();
        post({ type: 'annotations', op: 'delete', id: a.id });
      }, 'Delete highlight'));
    }
    bar.style.display = 'flex';
    bar.style.left = '0px';
    bar.style.top = '0px';
    var bw = bar.offsetWidth, bh = bar.offsetHeight, vw = viewWidth(), vh = window.innerHeight;
    var first = rects[0], last = rects[rects.length - 1];
    // Below the selection (the system's own menu goes above it), above it if there's no room.
    var top = last.bottom + 10;
    if (top + bh > vh - 8) top = first.top - bh - 10;
    top = Math.max(8, Math.min(vh - bh - 8, top));
    var left = Math.max(8, Math.min(vw - bw - 8, (last.left + last.right) / 2 - bw / 2));
    bar.style.left = left + 'px';
    bar.style.top = top + 'px';
  }

  function onSelection() {
    if (mouseDown || panel) return;
    var s = selection();
    if (s) {
      lastSel = s;
      var sel = window.getSelection();
      showBar(sel.getRangeAt(0).getClientRects(), null);
    } else if (!barPress && !barFor) {
      hideBar();
    }
  }

  function openPanel(kind, label) {
    closePanel();
    hideBar();
    panelBack = document.activeElement;
    panel = el('div', 'r-ui r-panel r-panel-' + kind);
    panel.setAttribute('data-r-ui', '');
    panel.setAttribute('role', 'dialog');
    panel.setAttribute('aria-modal', 'true');
    panel.setAttribute('aria-label', label);
    root.appendChild(panel);
    post({ type: 'panel', open: true });
    return panel;
  }

  function closePanel() {
    if (!panel) return;
    panel.remove();
    panel = null;
    post({ type: 'panel', open: false });
    if (panelBack && panelBack.focus) panelBack.focus();
    panelBack = null;
  }

  function quoteBlock(a) {
    var q = el('blockquote', 'r-quote', a.bookmark ? a.quote : a.quote);
    if (!a.bookmark) q.className += ' r-c-' + a.color;
    return q;
  }

  function openNote(id) {
    var a = find(id);
    if (!a) return;
    var p = openPanel('note', 'Note');
    p.appendChild(el('h2', 'r-title', a.note ? 'Edit note' : 'Add a note'));
    p.appendChild(quoteBlock(a));
    var box = el('textarea', 'r-text');
    box.value = a.note || '';
    box.setAttribute('aria-label', 'Note');
    box.maxLength = 10000;
    p.appendChild(box);
    var row = el('div', 'r-row');
    var save = function () { post({ type: 'annotations', op: 'note', id: a.id, note: box.value }); closePanel(); };
    row.appendChild(button('Cancel', 'r-btn', closePanel));
    row.appendChild(button('Save', 'r-btn r-primary', save));
    p.appendChild(row);
    box.addEventListener('keydown', function (e) {
      if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) { e.preventDefault(); save(); }
    });
    box.focus();
  }

  function chapterName(a) {
    return a.chapter || ('Chapter ' + (a.spine + 1));
  }

  function listItem(a, deleted) {
    var li = el('li', 'r-item');
    var head = el('div', 'r-meta');
    head.appendChild(el('span', 'r-chip' + (a.bookmark ? ' r-chip-bm' : ' r-c-' + a.color)));
    head.appendChild(el('span', '', (a.bookmark ? 'Bookmark' : (NAMES[a.color] || a.color)) + ' · ' + a.date));
    li.appendChild(head);
    li.appendChild(el('p', 'r-q', a.quote));
    if (a.note) li.appendChild(el('p', 'r-note', a.note));
    if (a.lost) li.appendChild(el('p', 'r-lost', 'This text is no longer in the book file. The note is kept.'));
    var row = el('div', 'r-row');
    if (deleted) {
      row.appendChild(button('Restore', 'r-btn', function () { post({ type: 'annotations', op: 'restore', id: a.id }); }, 'Restore: ' + a.quote.slice(0, 60)));
    } else {
      row.appendChild(button('Go to', 'r-btn', function () { goToItem(a); }, 'Go to: ' + a.quote.slice(0, 60)));
      if (!a.bookmark) row.appendChild(button(a.note ? 'Edit note' : 'Add note', 'r-btn', function () { openNote(a.id); }));
      row.appendChild(button('Delete', 'r-btn', function () { post({ type: 'annotations', op: 'delete', id: a.id }); }, 'Delete: ' + a.quote.slice(0, 60)));
    }
    li.appendChild(row);
    return li;
  }

  function goToItem(a) {
    closePanel();
    if (a.spine === ann.spine) {
      var m = document.querySelector('mark[data-ann="' + a.id + '"]');
      show(m ? pageOf(m) : pageOfOffset(a.start, a.progression));
    } else {
      post({ type: 'goto', spine: a.spine, progression: a.progression });
    }
  }

  function notebook() {
    var p = openPanel('list', 'Notes and highlights');
    copied = false;
    savingOpen = false;
    fillNotebook(p);
    var first = p.querySelector('button');
    if (first) first.focus();
  }

  function fillNotebook(p) {
    var scroll = p.scrollTop;
    p.textContent = '';
    var head = el('div', 'r-head');
    head.appendChild(el('h2', 'r-title', 'Notes'));
    var live = ann.items.filter(function (a) { return !a.deleted; });
    var gone = ann.items.filter(function (a) { return a.deleted; });
    if (live.length) head.appendChild(button(copied ? 'Copied' : 'Copy as Markdown', 'r-btn', function () { post({ type: 'annotations', op: 'export' }); }, 'Copy all notes and highlights as Markdown'));
    if (live.length) {
      var save = button('Save\u2026', 'r-btn', function () {
        savingOpen = !savingOpen;
        fillNotebook(p);
        var f = p.querySelector('.r-save-row button');
        if (f) f.focus();
      }, 'Save notes and highlights as a file');
      save.setAttribute('aria-expanded', savingOpen ? 'true' : 'false');
      head.appendChild(save);
    }
    head.appendChild(button('Close', 'r-btn r-primary', closePanel));
    p.appendChild(head);
    if (live.length && savingOpen) {
      // Markdown for notes apps, CSV for spreadsheets, JSON for other apps; the app asks where.
      var row = el('div', 'r-row r-save-row');
      row.setAttribute('role', 'group');
      row.setAttribute('aria-label', 'Save as');
      row.appendChild(el('span', 'r-row-label', 'Save as'));
      [['markdown', 'Markdown'], ['csv', 'CSV (spreadsheet)'], ['json', 'JSON']].forEach(function (f) {
        row.appendChild(button(f[1], 'r-btn', function () { post({ type: 'annotations', op: 'export', format: f[0] }); }, 'Save as ' + f[1]));
      });
      p.appendChild(row);
    }
    if (!live.length) p.appendChild(el('p', 'r-empty', 'No highlights yet. Select some text to highlight it or add a note.'));
    var chapter = null, list = null;
    live.forEach(function (a) {
      if (chapter !== a.spine) {
        chapter = a.spine;
        p.appendChild(el('h3', 'r-chapter', chapterName(a)));
        list = el('ul', 'r-list');
        p.appendChild(list);
      }
      list.appendChild(listItem(a, false));
    });
    if (gone.length) {
      var d = el('details', 'r-gone');
      d.appendChild(el('summary', '', 'Recently deleted (' + gone.length + ')'));
      d.appendChild(el('p', 'r-empty', 'Kept for 30 days.'));
      var ul = el('ul', 'r-list');
      gone.forEach(function (a) { ul.appendChild(listItem(a, true)); });
      d.appendChild(ul);
      p.appendChild(d);
    }
    p.scrollTop = scroll;
  }

  // ---- Text settings ("Aa") ----
  // The panel shows the settings the core serves (settings.css: --r-font-size and the
  // --r-set-* values) and sends every change as {type:"settings", value:"font_size=21;…"}.
  // The app keeps that string, adds the theme, hands it to the core and calls reader.restyle(),
  // which keeps the place. Sizes go in steps of 5 % (50 % to 300 % of 19 px).
  var BASE_SIZE = 19;
  var SIZES = (function () {
    var out = [BASE_SIZE], n;
    for (n = BASE_SIZE; n / 1.05 >= BASE_SIZE / 2; ) { n /= 1.05; out.unshift(Math.round(n * 2) / 2); }
    for (n = BASE_SIZE; n * 1.05 <= BASE_SIZE * 3; ) { n *= 1.05; out.push(Math.round(n * 2) / 2); }
    return out.filter(function (v, i, a) { return i === 0 || v !== a[i - 1]; });
  })();
  var SPACING = [['Compact', 1.3], ['Normal', 1.5], ['Relaxed', 1.8]];
  var MARGINS = [['Narrow', 12], ['Normal', 24], ['Wide', 48]];
  var FONTS = [['Book', 'book'], ['Serif', 'serif'], ['Sans', 'sans']];
  var DEFAULTS = { size: BASE_SIZE, font: 'book', spacing: 1.5, margin: 24, justify: true, publisher: true };

  function cssValue(name) {
    return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  }

  function currentSettings() {
    var num = function (name, fallback) { var v = parseFloat(cssValue(name)); return isFinite(v) ? v : fallback; };
    return {
      size: num('--r-font-size', DEFAULTS.size),
      font: cssValue('--r-set-font') || DEFAULTS.font,
      spacing: num('--r-line-height', DEFAULTS.spacing),
      margin: num('--r-margin', DEFAULTS.margin),
      justify: cssValue('--r-set-justify') !== '0',
      publisher: cssValue('--r-set-publisher') !== '0'
    };
  }

  function nearest(list, v) {
    var best = 0;
    list.forEach(function (x, i) { if (Math.abs(x - v) < Math.abs(list[best] - v)) best = i; });
    return best;
  }

  function sendSettings(t) {
    post({ type: 'settings', value: 'font_size=' + t.size + ';font=' + t.font + ';line_height=' + t.spacing +
      ';margin=' + t.margin + ';justify=' + (t.justify ? 1 : 0) + ';hyphenate=' + (t.justify ? 1 : 0) +
      ';publisher=' + (t.publisher ? 1 : 0) });
  }

  // The book's own stylesheets, on or off ("Publisher styles"). The reader's own are kept.
  function applyPublisher() {
    var on = cssValue('--r-set-publisher') !== '0';
    Array.prototype.forEach.call(document.querySelectorAll('link[rel~="stylesheet"], style'), function (n) {
      if ((n.localName === 'link' && ownStyle(n)) || n.hasAttribute('data-r-ui')) return;
      if (n.tagName.toLowerCase() === 'link') n.disabled = !on;
      else if (n.sheet) n.sheet.disabled = !on;
    });
  }

  // One step smaller (-1) or larger (+1): keys and the app's own buttons.
  function textSize(dir) {
    if (panel && panel.rStep) { panel.rStep(dir); return; }
    var t = currentSettings();
    var i = nearest(SIZES, t.size) + (dir < 0 ? -1 : 1);
    if (i < 0 || i >= SIZES.length) return;
    t.size = SIZES[i];
    sendSettings(t);
  }

  function typography() {
    var t = currentSettings();
    var p = openPanel('foot', 'Text settings');
    p.className += ' r-panel-type';
    var head = el('div', 'r-head');
    head.appendChild(el('h2', 'r-title', 'Text'));
    head.appendChild(button('Default', 'r-btn', function () {
      t = JSON.parse(JSON.stringify(DEFAULTS));
      change();
    }));
    head.appendChild(button('Done', 'r-btn r-primary', closePanel));
    p.appendChild(head);
    var body = el('div', 'r-type');
    p.appendChild(body);
    // Built once; a change only updates the controls (a redraw would lose quick taps and focus).
    var updates = [];
    var refresh = function () { updates.forEach(function (u) { u(); }); };
    var change = function () { sendSettings(t); refresh(); };
    p.rStep = function (dir) {
      var i = nearest(SIZES, t.size) + (dir < 0 ? -1 : 1);
      if (i < 0 || i >= SIZES.length) return;
      t.size = SIZES[i];
      change();
    };

    // A row of choices, one pressed (a segmented control).
    var choices = function (label, list, isOn, pick) {
      var row = el('div', 'r-row');
      var name = el('span', 'r-row-name', label);
      name.id = 'r-l-' + label.replace(/\W/g, '');
      row.appendChild(name);
      var g = el('div', 'r-seg');
      g.setAttribute('role', 'group');
      g.setAttribute('aria-labelledby', name.id);
      list.forEach(function (c) {
        var b = button(c[0], 'r-btn r-seg-btn', function () { pick(c[1]); change(); });
        updates.push(function () { b.setAttribute('aria-pressed', isOn(c[1]) ? 'true' : 'false'); });
        g.appendChild(b);
      });
      row.appendChild(g);
      body.appendChild(row);
    };

    var row = el('div', 'r-row');
    var sizeName = el('span', 'r-row-name', 'Size');
    sizeName.id = 'r-l-Size';
    row.appendChild(sizeName);
    var g = el('div', 'r-seg r-size');
    g.setAttribute('role', 'group');
    g.setAttribute('aria-labelledby', sizeName.id);
    var smaller = button('A\u2212', 'r-btn r-seg-btn r-smaller', function () { p.rStep(-1); });
    smaller.setAttribute('aria-label', 'Smaller text');
    var value = el('span', 'r-size-value');
    value.setAttribute('role', 'status');
    var larger = button('A+', 'r-btn r-seg-btn r-larger', function () { p.rStep(1); });
    larger.setAttribute('aria-label', 'Larger text');
    updates.push(function () {
      var i = nearest(SIZES, t.size);
      value.textContent = Math.round(SIZES[i] / BASE_SIZE * 100) + '\u202f%';
      // At the ends the button stays focusable (so the focus isn't lost) but does nothing.
      smaller.setAttribute('aria-disabled', i === 0 ? 'true' : 'false');
      larger.setAttribute('aria-disabled', i === SIZES.length - 1 ? 'true' : 'false');
    });
    g.appendChild(smaller); g.appendChild(value); g.appendChild(larger);
    row.appendChild(g);
    body.appendChild(row);
    choices('Font', FONTS, function (v) { return t.font === v; }, function (v) { t.font = v; });
    var sp = SPACING.map(function (c) { return c[1]; });
    choices('Line spacing', SPACING, function (v) { return sp[nearest(sp, t.spacing)] === v; }, function (v) { t.spacing = v; });
    var mg = MARGINS.map(function (c) { return c[1]; });
    choices('Margins', MARGINS, function (v) { return mg[nearest(mg, t.margin)] === v; }, function (v) { t.margin = v; });
    choices('Alignment', [['Justified', true], ['Left', false]], function (v) { return t.justify === v; }, function (v) { t.justify = v; });
    var pub = el('label', 'r-row r-check');
    var box = el('input');
    box.type = 'checkbox';
    box.addEventListener('change', function () { t.publisher = box.checked; change(); });
    updates.push(function () { box.checked = t.publisher; });
    pub.appendChild(box);
    pub.appendChild(el('span', 'r-row-name', 'Publisher styles'));
    pub.appendChild(el('span', 'r-row-hint', 'The book\u2019s own fonts, indents and spacing'));
    body.appendChild(pub);
    refresh();
    smaller.focus();
  }

  // ---- Search in the book ----
  // The panel asks the app ({type:"search", query}); the app asks the core, which searches
  // every chapter, and answers with reader.searchResults(json). A result in this chapter is
  // shown at once; one in another chapter is kept in sessionStorage while the app loads that
  // chapter ({type:"goto"}), and the new page opens on it (see start). The match is marked
  // with the CSS Custom Highlight API where the web view has it.
  var found = { query: '', hits: [], more: false, asked: '' };
  // Kept per book: the core names the book in <meta name="reader-book">.
  var bookMeta = document.querySelector('meta[name="reader-book"]');
  var LAST_KEY = 'reader-search:' + (bookMeta ? bookMeta.getAttribute('content') : '');
  // A chapter opened from a result is a new page: the last search comes back with it.
  try {
    var kept = JSON.parse(sessionStorage.getItem(LAST_KEY) || 'null');
    if (kept && typeof kept.query === 'string' && kept.hits) found = { query: kept.query, hits: kept.hits, more: !!kept.more, asked: kept.query };
  } catch (e) { /* none kept */ }
  var searchTimer = null;
  var FIND_KEY = 'reader-find:' + (bookMeta ? bookMeta.getAttribute('content') : '');

  function search() {
    var p = openPanel('list', 'Search in book');
    p.className += ' r-panel-search';
    var head = el('div', 'r-head');
    head.appendChild(el('h2', 'r-title', 'Search'));
    head.appendChild(button('Close', 'r-btn r-primary', closePanel));
    p.appendChild(head);
    var box = el('input', 'r-text r-search');
    box.type = 'search';
    box.setAttribute('aria-label', 'Search in book');
    box.placeholder = 'Words in this book';
    box.maxLength = 200;
    box.value = found.query;
    box.setAttribute('enterkeyhint', 'search');
    box.setAttribute('autocomplete', 'off');
    p.appendChild(box);
    var status = el('p', 'r-empty r-search-status');
    status.setAttribute('role', 'status');
    p.appendChild(status);
    var list = el('div', 'r-results');
    p.appendChild(list);
    var ask = function (now) {
      clearTimeout(searchTimer);
      searchTimer = null;
      var q = box.value.trim();
      if (q === found.asked && !now) return;
      if (q.length < 2) {
        found = { query: q, hits: [], more: false, asked: q };
        fillResults(p);
        return;
      }
      found.asked = q;
      status.textContent = 'Searching\u2026';
      post({ type: 'search', query: q });
    };
    box.addEventListener('input', function () {
      clearTimeout(searchTimer);
      searchTimer = setTimeout(function () { ask(false); }, 350);
    });
    box.addEventListener('keydown', function (e) {
      if (e.key === 'Enter') { e.preventDefault(); ask(true); }
    });
    fillResults(p);
    box.focus();
    if (box.select) box.select();
  }

  function fillResults(p) {
    var status = p.querySelector('.r-search-status');
    var list = p.querySelector('.r-results');
    if (!status || !list) return;
    list.textContent = '';
    var n = found.hits.length;
    if (!found.query || found.query.length < 2) status.textContent = 'Type at least two letters.';
    else if (!n) status.textContent = 'No results for \u201c' + found.query + '\u201d.';
    else status.textContent = (found.more ? 'More than ' + n + ' results; showing the first ' + n : n + (n === 1 ? ' result' : ' results')) + '.';
    var chapter = null, ul = null;
    found.hits.forEach(function (h, i) {
      if (chapter !== h.spine) {
        chapter = h.spine;
        list.appendChild(el('h3', 'r-chapter', h.chapter || ('Chapter ' + (h.spine + 1))));
        ul = el('ul', 'r-list');
        list.appendChild(ul);
      }
      var li = el('li', 'r-item');
      var b = el('button', 'r-hit');
      b.type = 'button';
      // The core keeps the spaces next to the match, so the three join as the text reads.
      b.appendChild(document.createTextNode((h.before ? '\u2026' + h.before : '')));
      b.appendChild(el('mark', 'r-hit-mark', h.quote));
      b.appendChild(document.createTextNode((h.after ? h.after + '\u2026' : '')));
      b.setAttribute('aria-label', 'Result ' + (i + 1) + ' of ' + n + ', ' + (h.chapter || 'Chapter ' + (h.spine + 1)) + ': ' + h.before + h.quote + h.after);
      b.addEventListener('click', function (e) { e.preventDefault(); e.stopPropagation(); goToHit(h); });
      li.appendChild(b);
      ul.appendChild(li);
    });
  }

  function searchResults(answer) {
    if (!answer || typeof answer.query !== 'string') return;
    if (answer.query !== found.asked) return; // an older question; a newer one is on its way
    found = { query: answer.query, hits: answer.hits || [], more: !!answer.more, asked: answer.query };
    try { sessionStorage.setItem(LAST_KEY, JSON.stringify(found)); } catch (e) { /* too big or not allowed: not kept */ }
    if (panel && panel.className.indexOf('r-panel-search') >= 0) fillResults(panel);
  }

  // Marks the match (without touching the book's text) and returns its page, or -1.
  function markHit(h) {
    // The core counts the chapter's text as the page does, so the occurrence nearest to its
    // place is the one (the words around it are for showing only).
    var at = locate({ start: h.start, end: h.end, quote: h.quote }, bodyText());
    if (!at) return -1;
    var r = rangeAt(at[0], at[1]);
    if (!r) return -1;
    try {
      if (window.CSS && CSS.highlights && window.Highlight) CSS.highlights.set('reader-found', new Highlight(r));
    } catch (e) { /* no highlight; the page still opens there */ }
    var rects = r.getClientRects();
    return rects.length ? pageOfRect(rects[0]) : -1;
  }

  function clearHit() {
    try { if (window.CSS && CSS.highlights) CSS.highlights.delete('reader-found'); } catch (e) { /* none */ }
  }

  function goToHit(h) {
    closePanel();
    if (h.spine === ann.spine) {
      var pg = markHit(h);
      show(pg >= 0 ? pg : Math.floor(h.progression * pages + 1e-6));
      markHit(h); // turning to it cleared the mark of the page before
      return;
    }
    try { sessionStorage.setItem(FIND_KEY, JSON.stringify({ hit: h, until: Date.now() + 15000 })); } catch (e) { /* opens near it instead */ }
    post({ type: 'goto', spine: h.spine, progression: h.progression });
  }

  // A result picked in another chapter: if this is its chapter, the page to open on.
  var findHold = 0, findPage = -1;
  function pendingHit() {
    var saved = null;
    try { saved = JSON.parse(sessionStorage.getItem(FIND_KEY) || 'null'); sessionStorage.removeItem(FIND_KEY); } catch (e) { saved = null; }
    if (!saved || !saved.hit || Date.now() > saved.until) return -1;
    var pg = markHit(saved.hit);
    if (pg >= 0) { findPage = pg; findHold = Date.now() + 2000; }
    return pg;
  }

  function annotations(answer) {
    if (!answer || !answer.items) return;
    var openGone = panel && panel.querySelector('details[open]');
    ann.items = answer.items;
    if (answer.colors && answer.colors.length) ann.colors = answer.colors;
    if (typeof answer.spine === 'number') ann.spine = answer.spine;
    render();
    if (answer.markdown) {
      post({ type: 'copy', text: answer.markdown });
      copied = true;
    }
    if (answer.file && answer.file.name && typeof answer.file.text === 'string') {
      post({ type: 'save', name: answer.file.name, mime: answer.file.mime || 'text/plain', text: answer.file.text });
      savingOpen = false;
    }
    if (panel && panel.className.indexOf('r-panel-list') >= 0) {
      fillNotebook(panel);
      if (openGone) { var d = panel.querySelector('details'); if (d) d.open = true; }
    }
    if (answer.added && noteAfterAdd) {
      noteAfterAdd = false;
      openNote(answer.added);
    }
  }

  document.addEventListener('selectionchange', onSelection);
  document.addEventListener('mousedown', function (e) { if (!ui(e.target) && e.button === 0) mouseDown = true; }, true);
  document.addEventListener('mouseup', function () {
    if (!mouseDown) return;
    mouseDown = false;
    onSelection();
  }, true);

  // ---- Dictionary: answers from the dictionaries the person added (not on Apple, which
  // shows its own) ----

  var lookingUp = '';

  // `options.elsewhere`: the app can hand the words to another app (Android's dictionary apps).
  function lookupResults(answer, report, options) {
    if (!answer) return;
    var word = answer.word || lookingUp;
    var dicts = answer.dictionaries || [];
    var results = answer.results || [];
    var p = panel && panel.className.indexOf('r-panel-lookup') >= 0 ? panel : openPanel('lookup', 'Dictionary');
    p.textContent = '';
    var head = el('div', 'r-head');
    head.appendChild(el('h2', 'r-title', word || 'Dictionary'));
    head.appendChild(button('Close', 'r-btn r-primary', closePanel));
    p.appendChild(head);
    if (report) {
      var note = el('div', 'r-lookup-report');
      note.setAttribute('role', 'status');
      if (report.added && report.added.length) note.appendChild(el('p', '', 'Added: ' + report.added.join(', ') + '.'));
      (report.failed || []).forEach(function (f) {
        note.appendChild(el('p', 'r-lookup-failed', f.file + ': ' + f.reason));
      });
      if (note.childNodes.length) p.appendChild(note);
    }
    var addButton = function (label) {
      return button(label, 'r-btn', function () { post({ type: 'addDictionary', text: word }); },
        'Add a StarDict dictionary from a file');
    };
    if (!dicts.length) {
      p.appendChild(el('p', 'r-empty', 'No dictionary yet. This device has no built-in dictionary, so add one you have: a StarDict dictionary (a .zip or .tar.gz, or its .ifo, .idx and .dict files).'));
      var row = el('div', 'r-row r-save-row');
      row.appendChild(addButton('Add Dictionary\u2026'));
      p.appendChild(row);
    } else if (!results.length) {
      p.appendChild(el('p', 'r-empty', word ? 'No entry for \u201c' + word + '\u201d in your dictionaries.' : 'Select a word to look it up.'));
    }
    if (options && options.elsewhere && word && !results.length) {
      var other = el('div', 'r-row r-save-row');
      other.appendChild(button('Look Up in Another App\u2026', 'r-btn', function () {
        closePanel();
        post({ type: 'lookupElsewhere', text: word });
      }, 'Look up \u201c' + word + '\u201d in another app'));
      p.appendChild(other);
    }
    var last = null;
    results.forEach(function (r) {
      if (r.dictionary !== last) {
        last = r.dictionary;
        p.appendChild(el('h3', 'r-chapter', r.dictionary));
      }
      var item = el('div', 'r-def');
      item.appendChild(el('p', 'r-def-word', r.word));
      // Text only: entries come from files the person added and are never run as markup.
      item.appendChild(el('p', 'r-def-text', r.text));
      p.appendChild(item);
    });
    if (dicts.length) {
      var d = el('details', 'r-gone');
      d.appendChild(el('summary', '', 'Dictionaries (' + dicts.length + ')'));
      var list = el('ul', 'r-list');
      dicts.forEach(function (x) {
        var li = el('li', 'r-item');
        li.appendChild(el('p', 'r-def-word', x.name));
        if (x.words) li.appendChild(el('p', 'r-meta', x.words.toLocaleString() + ' words'));
        var row = el('div', 'r-row');
        var armed = false;
        var remove = button('Remove', 'r-btn', function () {
          if (!armed) {
            armed = true;
            remove.textContent = 'Remove \u201c' + x.name + '\u201d?';
            return;
          }
          post({ type: 'removeDictionary', value: x.id, text: word });
        }, 'Remove the dictionary ' + x.name + ' from this device');
        row.appendChild(remove);
        li.appendChild(row);
        list.appendChild(li);
      });
      d.appendChild(list);
      var addRow = el('div', 'r-row r-save-row');
      addRow.appendChild(addButton('Add Dictionary\u2026'));
      d.appendChild(addRow);
      if (report) d.open = true;
      p.appendChild(d);
    }
    var first = p.querySelector('button');
    if (first) first.focus();
  }

  // ---- Read aloud: the page picks the sentences (skipping note markers), highlights the one
  // being spoken and keeps it on screen; the app speaks each with a system voice and answers
  // reader.spoken(id). At a chapter's end it goes on in the next chapter. ----

  var READ_KEY = 'reader-aloud:' + (bookMeta ? bookMeta.getAttribute('content') : '');
  var RATES = [1, 1.25, 1.5, 2, 0.75];
  var aloud = { on: false, playing: false, list: null, at: 0, seq: 0, rate: 1, bar: null, note: '' };
  try { aloud.rate = RATES.indexOf(parseFloat(localStorage.getItem('reader-rate'))) >= 0 ? parseFloat(localStorage.getItem('reader-rate')) : 1; } catch (e) { /* 1x */ }

  var BLOCK = /^(p|div|li|h[1-6]|blockquote|td|th|dd|dt|figcaption|pre|section|article|header|footer|body|table|tr|ul|ol|dl|figure|main|nav)$/;

  // Left out of reading: the reader's own pieces, note markers, notes themselves, ruby readings.
  function silent(n) {
    for (var e = n.parentNode; e && e !== document.body; e = e.parentNode) {
      if (e.nodeType !== 1) continue;
      var name = e.localName;
      if (name === 'script' || name === 'style' || name === 'rt' || name === 'rp' || name === 'noscript' || e.hasAttribute('data-r-ui') || e.hidden) return true;
      if (name === 'a' && noteRef(e)) return true;
      if (/(^|\s)(doc-)?(footnote|endnote|rearnote|note|footnotes|endnotes|rearnotes)(\s|$)/.test(epubType(e)) && /^(aside|section|div|li|ol|p)$/.test(name)) return true;
    }
    return false;
  }

  function blockOf(n) {
    for (var e = n.parentNode; e; e = e.parentNode) if (e.nodeType === 1 && BLOCK.test(e.localName)) return e;
    return document.body;
  }

  // The chapter's sentences: [{text, sn, so, en, eo}] (start and end text node and offset).
  function sentences() {
    var out = [];
    if (!document.body) return out;
    var lang = root.getAttribute('lang') || root.getAttribute('xml:lang') || document.body.getAttribute('lang') || undefined;
    var seg = null;
    try { if (window.Intl && Intl.Segmenter) seg = new Intl.Segmenter(lang, { granularity: 'sentence' }); } catch (e) { seg = null; }
    var walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    var runs = [], text = '', blk = null;
    var flush = function () {
      if (!runs.length) return;
      var parts = [];
      if (seg) {
        var it = seg.segment(text)[Symbol.iterator]();
        for (var r = it.next(); !r.done; r = it.next()) parts.push([r.value.index, r.value.index + r.value.segment.length]);
      } else {
        var re = /[^.!?…]+(?:[.!?…]+["'”’)\]]*|$)\s*/g, m;
        while ((m = re.exec(text)) && m[0].length) parts.push([m.index, m.index + m[0].length]);
      }
      parts.forEach(function (pp) {
        var a = pp[0], b = pp[1];
        while (a < b && /\s/.test(text.charAt(a))) a++;
        while (b > a && /\s/.test(text.charAt(b - 1))) b--;
        if (b <= a || !/[\p{L}\p{N}]/u.test(text.slice(a, b))) return;
        var at = function (off, end) {
          for (var i = 0; i < runs.length; i++) {
            var r = runs[i];
            if (off < r.start + r.node.data.length || (end && off === r.start + r.node.data.length)) return [r.node, off - r.start];
          }
          var l = runs[runs.length - 1];
          return [l.node, l.node.data.length];
        };
        var s0 = at(a, false), e0 = at(b, true);
        out.push({ text: text.slice(a, b).replace(/\s+/g, ' '), sn: s0[0], so: s0[1], en: e0[0], eo: e0[1] });
      });
      runs = [];
      text = '';
    };
    for (var n = walker.nextNode(); n; n = walker.nextNode()) {
      if (!n.data || silent(n)) continue;
      var b = blockOf(n);
      if (b !== blk) { flush(); blk = b; }
      runs.push({ node: n, start: text.length });
      text += n.data;
    }
    flush();
    return out;
  }

  function sentenceRange(s) {
    try {
      var r = document.createRange();
      r.setStart(s.sn, s.so);
      r.setEnd(s.en, s.eo);
      return r;
    } catch (e) { return null; }
  }

  // Where to start: the selection, else the first sentence on the page shown.
  function firstSentence(list) {
    var sel = window.getSelection();
    if (sel && !sel.isCollapsed && sel.rangeCount) {
      var sr = sel.getRangeAt(0);
      for (var i = 0; i < list.length; i++) {
        var r = sentenceRange(list[i]);
        if (r && r.compareBoundaryPoints(Range.START_TO_END, sr) > 0) return i;
      }
    }
    for (var j = 0; j < list.length; j++) {
      var rr = sentenceRange(list[j]);
      var rects = rr ? rr.getClientRects() : [];
      if (rects.length && pageOfRect(rects[rects.length - 1]) >= page) return j;
    }
    return 0;
  }

  function aloudBar() {
    if (aloud.bar) return aloud.bar;
    var b = el('div', 'r-ui r-aloud');
    b.setAttribute('data-r-ui', '');
    b.setAttribute('role', 'toolbar');
    b.setAttribute('aria-label', 'Read aloud');
    b.addEventListener('mousedown', function (e) { e.preventDefault(); });
    root.appendChild(b);
    aloud.bar = b;
    return b;
  }

  function fillAloud() {
    var b = aloudBar();
    b.textContent = '';
    b.appendChild(button('⏮', 'r-btn', function () { if (aloud.list) speakAt(Math.max(0, aloud.at - 1)); }, 'Previous sentence'));
    var play = button(aloud.playing ? 'Pause' : 'Play', 'r-btn r-primary', function () { aloud.playing ? pauseAloud() : speakAt(aloud.at); }, aloud.playing ? 'Pause reading aloud' : 'Go on reading aloud');
    b.appendChild(play);
    b.appendChild(button('⏭', 'r-btn', function () { if (aloud.list) speakAt(Math.min(aloud.list.length - 1, aloud.at + 1)); }, 'Next sentence'));
    b.appendChild(button(String(aloud.rate) + '×', 'r-btn', function () {
      aloud.rate = RATES[(RATES.indexOf(aloud.rate) + 1) % RATES.length];
      try { localStorage.setItem('reader-rate', String(aloud.rate)); } catch (e) { /* this session only */ }
      if (aloud.playing) speakAt(aloud.at); else fillAloud();
    }, 'Speed ' + aloud.rate + ' times; change'));
    var label = el('span', 'r-aloud-note', aloud.note || 'System voice');
    label.setAttribute('role', 'status');
    b.appendChild(label);
    b.appendChild(button('✕', 'r-btn', stopAloud, 'Stop reading aloud'));
    b.style.display = 'flex';
  }

  function markSpoken(r) {
    try {
      if (!window.CSS || !CSS.highlights || !window.Highlight) return;
      if (r) CSS.highlights.set('reader-speaking', new Highlight(r)); else CSS.highlights.delete('reader-speaking');
    } catch (e) { /* no mark; the voice goes on */ }
  }

  function speakAt(i) {
    if (!aloud.list) aloud.list = sentences();
    if (!aloud.list.length) { aloud.note = 'Nothing to read on this page.'; aloud.playing = false; fillAloud(); return; }
    aloud.on = true;
    aloud.playing = true;
    aloud.note = '';
    aloud.at = Math.max(0, Math.min(aloud.list.length - 1, i));
    var s = aloud.list[aloud.at];
    var r = sentenceRange(s);
    markSpoken(r);
    // The page follows the voice.
    var rects = r ? r.getClientRects() : [];
    if (rects.length) {
      var pg = pageOfRect(rects[0]);
      if (pg !== page) show(pg);
    }
    aloud.seq++;
    var lang = root.getAttribute('lang') || root.getAttribute('xml:lang') || '';
    post({ type: 'speak', text: s.text, value: String(aloud.seq), lang: lang, rate: aloud.rate });
    fillAloud();
  }

  function pauseAloud() {
    aloud.playing = false;
    aloud.seq++;
    post({ type: 'speakStop' });
    fillAloud();
  }

  function stopAloud() {
    aloud.on = false;
    aloud.playing = false;
    aloud.seq++;
    aloud.list = null;
    post({ type: 'speakStop' });
    markSpoken(null);
    try { sessionStorage.removeItem(READ_KEY); } catch (e) { /* none kept */ }
    if (aloud.bar) { aloud.bar.remove(); aloud.bar = null; }
  }

  // The app finished speaking sentence `id`: on to the next, or the next chapter.
  function spoken(id) {
    if (!aloud.playing || String(id) !== String(aloud.seq) || !aloud.list) return;
    if (aloud.at + 1 < aloud.list.length) { speakAt(aloud.at + 1); return; }
    if (!neighbour('next')) {
      aloud.playing = false;
      aloud.note = 'End of the book.';
      markSpoken(null);
      fillAloud();
      return;
    }
    try { sessionStorage.setItem(READ_KEY, JSON.stringify({ until: Date.now() + 30000 })); } catch (e) { /* stops at the chapter end */ }
    aloud.list = null;
    markSpoken(null);
    if (!swap('next')) post({ type: 'boundary', dir: 'next' });
  }

  // A new chapter is shown: go on reading if reading aloud ran into it.
  function aloudArrived() {
    var saved = null;
    try { saved = JSON.parse(sessionStorage.getItem(READ_KEY) || 'null'); sessionStorage.removeItem(READ_KEY); } catch (e) { saved = null; }
    aloud.list = null;
    if (saved && Date.now() < saved.until) { speakAt(0); return; }
    if (aloud.on) { aloud.playing = false; markSpoken(null); fillAloud(); }
  }

  // The app's Read Aloud button: start (from the selection or this page), or pause and go on.
  function readAloud() {
    if (aloud.playing) { pauseAloud(); return; }
    if (aloud.on && aloud.list) { speakAt(aloud.at); return; }
    aloud.list = sentences();
    hideBar();
    speakAt(firstSentence(aloud.list));
  }

  // The app stopped the voice (it left the screen) or has none.
  function stopReading(note) {
    if (!aloud.on) return;
    aloud.playing = false;
    aloud.seq++;
    if (note) aloud.note = String(note);
    fillAloud();
  }

  window.reader = {
    next: next,
    prev: prev,
    restyle: restyle,
    // A goTo right after opening on a search result (the app restoring the place it asked
    // for) keeps the result's page.
    goTo: function (p) { show(findHold && Date.now() < findHold ? findPage : Math.floor(p * pages + 1e-6)); },
    search: search,
    searchResults: searchResults,
    lookupResults: lookupResults,
    readAloud: readAloud,
    spoken: spoken,
    stopReading: stopReading,
    typography: typography,
    textSize: textSize,
    annotations: annotations,
    notebook: notebook,
    bookmark: bookmark,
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
