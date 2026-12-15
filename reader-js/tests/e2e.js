/* End-to-end tests of the page script, run by scripts/e2e-page-tests.py in headless Chrome.
   Loaded before reader.js on chapters served through the core by core/examples/e2e_server.rs,
   which plays the app: highlight messages go to the core, and /__test/sync hands them to a
   second device through a sync folder. Results go to /__test/result. Test-only. */
(function () {
  'use strict';
  var msgs = [];
  var failures = [];
  var passed = 0;
  var spine = /ch2/.test(location.pathname) ? 1 : 0;

  function log(s) { fetch('/__test/log', { method: 'POST', body: String(s) }); }

  // The app's side of the bridge.
  window.chrome = window.chrome || {};
  window.chrome.webview = {
    postMessage: function (s) {
      var m = JSON.parse(s);
      msgs.push(m);
      if (m.type === 'annotations') {
        var body = JSON.stringify(m);
        fetch('/__test/bridge?spine=' + spine, { method: 'POST', body: body })
          .then(function (r) { return r.text(); })
          .then(function (t) { window.reader.annotations(JSON.parse(t)); });
      }
      if (m.type === 'settings') {
        fetch('/__test/settings', { method: 'POST', body: m.value })
          .then(function () { window.reader.restyle(); });
      }
      if (m.type === 'search') {
        fetch('/__test/search', { method: 'POST', body: m.query })
          .then(function (r) { return r.text(); })
          .then(function (t) { window.reader.searchResults(JSON.parse(t)); });
      }
    }
  };

  function ok(cond, name, detail) {
    if (cond) passed++;
    else failures.push(name + (detail !== undefined ? ' (' + detail + ')' : ''));
  }
  function wait(ms) { return new Promise(function (r) { setTimeout(r, ms); }); }
  async function until(fn, ms) {
    var end = Date.now() + (ms || 3000);
    while (Date.now() < end) { if (fn()) return true; await wait(25); }
    return false;
  }
  function last(type) {
    for (var i = msgs.length - 1; i >= 0; i--) if (msgs[i].type === type) return msgs[i];
    return null;
  }
  function state() { return JSON.parse(window.reader.state()); }
  function clickAt(x, y) {
    var t = document.elementFromPoint(x, y) || document.body;
    t.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, clientX: x, clientY: y, view: window }));
  }
  function pageOfEl(e) {
    var r = e.getBoundingClientRect();
    return Math.floor((r.left + window.scrollX) / window.innerWidth);
  }
  function visible(el) { return !!el && el.style.display !== 'none' && el.getClientRects().length > 0; }

  async function run() {
    if (!(await until(function () { return last('ready'); }, 5000))) { failures.push('no ready message'); return; }
    var ready = last('ready');
    ok(ready.pages >= 4, 'a long chapter has several pages', ready.pages);
    ok(ready.page === 0 && ready.progression === 0, 'opens at the start');
    ok(typeof ready.ms === 'number' && ready.ms < 3000, 'ready quickly (ms since load)', ready.ms);

    // Security: the book's own script and inline handler never ran.
    ok(window.__evil === undefined, "the book's script did not run");
    ok(window.__evil2 === undefined, "the book's inline handler did not run");

    // Turning pages: keys, taps, and the chapter edges.
    window.reader.next();
    ok(state().page === 1 && last('page').page === 1, 'next() turns a page');
    window.reader.prev();
    ok(state().page === 0, 'prev() turns back');
    window.reader.prev();
    ok(last('boundary') && last('boundary').dir === 'prev', 'before the first page asks for the previous chapter');
    var w = window.innerWidth, h = window.innerHeight;
    var pad = parseFloat(getComputedStyle(document.documentElement).paddingLeft);
    clickAt(w - pad / 2, h / 2);
    ok(state().page === 1, 'a click in the right margin turns forward', state().page);
    clickAt(pad / 2, h / 2);
    ok(state().page === 0, 'a click in the left margin turns back', state().page);
    var menusBefore = msgs.filter(function (m) { return m.type === 'menu'; }).length;
    clickAt(pad + 15, h / 2);
    ok(state().page === 0, 'a click on the text near its edge never turns the page', state().page);
    ok(msgs.filter(function (m) { return m.type === 'menu'; }).length === menusBefore + 1, 'a click on the text opens the controls');
    var menus = msgs.filter(function (m) { return m.type === 'menu'; }).length;
    clickAt(w * 0.5, h * 0.75);
    ok(msgs.filter(function (m) { return m.type === 'menu'; }).length === menus + 1, 'a tap in the middle opens the controls');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }));
    ok(state().page === 1, 'the right arrow key turns a page');
    // Swipes follow the finger: a slow short drag springs back, a long one turns the page.
    function touchAt(type, x) {
      var t = new Touch({ identifier: 1, target: document.body, clientX: x, clientY: h / 2 });
      document.body.dispatchEvent(new TouchEvent(type, { bubbles: true, cancelable: true, touches: type === 'touchend' ? [] : [t], changedTouches: [t] }));
    }
    if (window.Touch && window.TouchEvent) {
      var at = state().page;
      touchAt('touchstart', w * 0.6);
      touchAt('touchmove', w * 0.6 - 20);
      ok(/translate3d\(-20px/.test(document.body.style.transform), 'the page follows the finger', document.body.style.transform);
      await wait(400);
      touchAt('touchmove', w * 0.6 - 30);
      touchAt('touchend', w * 0.6 - 30);
      ok(state().page === at, 'a slow short drag springs back', state().page);
      touchAt('touchstart', w * 0.8);
      for (var x = w * 0.8; x >= w * 0.3; x -= 40) touchAt('touchmove', x);
      touchAt('touchend', w * 0.3);
      ok(state().page === at + 1, 'a long swipe turns one page', state().page);
      await wait(400);
      ok(!document.body.style.transform, 'the page settles in place after the swipe', document.body.style.transform);
      window.reader.prev();
    }
    // Mouse wheel and trackpad: one page per gesture, however many events it sends.
    var before = state().page;
    for (var k = 0; k < 15; k++) document.body.dispatchEvent(new WheelEvent('wheel', { deltaY: 12, bubbles: true, cancelable: true }));
    ok(state().page === before + 1, 'one wheel gesture turns exactly one page', state().page - before);
    await wait(300);
    for (k = 0; k < 15; k++) document.body.dispatchEvent(new WheelEvent('wheel', { deltaY: -12, bubbles: true, cancelable: true }));
    ok(state().page === before, 'wheeling back turns one page back', state().page);

    window.reader.goTo(0.5);
    var mid = state();
    ok(Math.abs(mid.progression - 0.5) < 0.2, 'goTo(0.5) lands mid-chapter', mid.progression);
    window.reader.goTo(1);
    window.reader.next();
    ok(last('boundary').dir === 'next', 'past the last page moves to the next chapter');
    if (last('boundary').swapped) { await wait(400); window.reader.prev(); } // back into chapter one
    window.reader.goTo(0);

    // Footnote in the same file.
    document.getElementById('ref1').click();
    var pop = document.querySelector('.r-panel-foot');
    ok(pop && /whiteness of the whale/.test(pop.textContent), 'same-file footnote shows in a pop-up', pop && pop.textContent);
    ok(pop && !/↩/.test(pop.textContent), 'the link back is left out of the pop-up');
    ok(state().page === 0, 'opening a footnote does not move the page');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    ok(!document.querySelector('.r-panel-foot'), 'Escape closes the footnote');

    // Footnote in another file (read through the page rules: connect-src 'self').
    document.getElementById('ref2').click();
    ok(await until(function () { return document.querySelector('.r-panel-foot'); }), 'other-file footnote opens');
    pop = document.querySelector('.r-panel-foot');
    ok(pop && /kept in another file/.test(pop.textContent), 'other-file footnote text', pop && pop.textContent);
    var close = pop && pop.querySelector('.r-primary');
    if (close) close.click();

    // A link within the chapter, then Back.
    document.getElementById('jump').click();
    var far = state().page;
    ok(far > 0, 'an internal link jumps forward', far);
    var back = document.querySelector('.r-back');
    ok(visible(back), 'Back appears after a jump');
    back.querySelector('button').click();
    ok(state().page === 0, 'Back returns to the page before the jump', state().page);
    ok(!visible(back), 'Back goes away after use');

    // A link to another chapter goes to the app and leaves the way back.
    document.getElementById('other').click();
    var link = last('link');
    ok(link && /ch2\.xhtml#top$/.test(link.href), 'a link to another chapter goes to the app', link && link.href);
    var stored = JSON.parse(sessionStorage.getItem('r-back') || 'null');
    ok(stored && /ch1\.xhtml#rp=/.test(stored.href), 'the way back is kept for the next chapter');
    sessionStorage.removeItem('r-back');

    // Highlight: select words, pick yellow; the core stores it; a second device gets it.
    var p = document.getElementById('hl');
    var text = p.firstChild;
    var i = text.data.indexOf('harbour lamp');
    var range = document.createRange();
    range.setStart(text, i);
    range.setEnd(text, i + 'harbour lamp'.length);
    var sel = window.getSelection();
    sel.removeAllRanges();
    sel.addRange(range);
    document.dispatchEvent(new Event('selectionchange'));
    ok(await until(function () { return visible(document.querySelector('.r-bar')); }), 'the colour bar appears over a selection');
    var lookUp = Array.prototype.slice.call(document.querySelectorAll('.r-bar button')).filter(function (x) { return x.textContent === 'Look Up'; })[0];
    ok(!!lookUp, 'a short selection can be looked up');
    var yellow = document.querySelector('.r-bar [aria-label="Yellow highlight"]') || document.querySelector('.r-bar .r-swatch');
    ok(!!yellow, 'the yellow swatch is there');
    if (yellow) yellow.click();
    ok(await until(function () { return document.querySelector('mark[data-ann]'); }), 'the highlight is drawn after the core stores it');
    var mark = document.querySelector('mark[data-ann]');
    ok(mark && mark.textContent === 'harbour lamp', 'the highlight covers the selected words', mark && mark.textContent);
    var synced = await (await fetch('/__test/sync')).text();
    ok(/^yellow\|harbour lamp\|$/m.test(synced), 'a second device receives the highlight through sync', synced);

    // Dictionary: Look Up on a highlight asks the app; the answer is shown as text only.
    msgs.length = 0;
    document.querySelector('mark[data-ann]').dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, view: window }));
    var lu = await until(function () { return Array.prototype.slice.call(document.querySelectorAll('.r-bar button')).some(function (x) { return x.textContent === 'Look Up' && visible(x); }); }, 1500);
    if (lu) {
      Array.prototype.slice.call(document.querySelectorAll('.r-bar button')).filter(function (x) { return x.textContent === 'Look Up'; })[0].click();
      ok(last('lookup') && last('lookup').text === 'harbour lamp', 'Look Up asks the app for the selected words', JSON.stringify(last('lookup')));
    } else {
      ok(false, 'tapping a highlight offers Look Up');
    }
    window.reader.lookupResults({ word: 'harbour', results: [], dictionaries: [] });
    var dp = document.querySelector('.r-panel-lookup');
    ok(dp && /No dictionary yet/.test(dp.textContent), 'without a dictionary the panel says how to add one');
    msgs.length = 0;
    var addB = dp && Array.prototype.slice.call(dp.querySelectorAll('button')).filter(function (x) { return /Add Dictionary/.test(x.textContent); })[0];
    if (addB) addB.click();
    ok(last('addDictionary') && last('addDictionary').text === 'harbour', 'Add Dictionary asks the app for files', JSON.stringify(last('addDictionary')));
    window.reader.lookupResults({ word: 'harbour', results: [], dictionaries: [] }, null, { elsewhere: true });
    msgs.length = 0;
    var away = Array.prototype.slice.call(document.querySelectorAll('.r-panel-lookup button')).filter(function (x) { return /Another App/.test(x.textContent); })[0];
    if (away) away.click();
    ok(last('lookupElsewhere') && last('lookupElsewhere').text === 'harbour' && !document.querySelector('.r-panel-lookup'), 'another app can be asked instead, where the app offers one');
    window.reader.lookupResults(
      { word: 'harbour', results: [{ dictionary: 'Tiny', word: 'harbour', text: 'A port.\n<img src=x onerror="window.__evil3=1">' }],
        dictionaries: [{ id: 'tiny', name: 'Tiny', words: 3 }] },
      { added: ['Tiny'], failed: [{ file: 'notes.txt', reason: 'Not a dictionary.' }] });
    dp = document.querySelector('.r-panel-lookup');
    ok(dp && /A port\./.test(dp.textContent) && !dp.querySelector('img'), 'entries are shown as text, never as markup');
    ok(dp && /Added: Tiny\./.test(dp.textContent) && /notes\.txt: Not a dictionary\./.test(dp.textContent), 'adding says what was added and what failed');
    msgs.length = 0;
    var rm = dp && Array.prototype.slice.call(dp.querySelectorAll('button')).filter(function (x) { return x.textContent === 'Remove'; })[0];
    if (rm) rm.click();
    ok(!last('removeDictionary'), 'Remove asks once more first');
    if (rm) rm.click();
    ok(last('removeDictionary') && last('removeDictionary').value === 'tiny', 'then the app removes it', JSON.stringify(last('removeDictionary')));
    await wait(50);
    ok(window.__evil3 === undefined, 'nothing in an entry runs');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    ok(!document.querySelector('.r-panel-lookup'), 'Escape closes the dictionary');

    // Read aloud: sentences in order, note markers left out, the sentence marked.
    window.getSelection().removeAllRanges();
    window.reader.goTo(0);
    msgs.length = 0;
    window.reader.readAloud();
    var sp1 = last('speak');
    ok(sp1 && sp1.text === 'Chapter One' && sp1.value, 'read aloud starts at the top of the page shown', JSON.stringify(sp1));
    ok(document.querySelector('.r-aloud'), 'the read-aloud controls appear');
    ok(!window.CSS || !CSS.highlights || CSS.highlights.has('reader-speaking'), 'the sentence being read is marked');
    window.reader.spoken(sp1 && sp1.value);
    var sp2 = last('speak');
    ok(sp2 && sp2.text === 'It was white.', 'a footnote marker is not read', JSON.stringify(sp2));
    window.reader.spoken(sp2 && sp2.value);
    ok(last('speak').text === 'So said the keeper.', 'nor a superscript note number', last('speak').text);
    window.reader.spoken('stale');
    ok(last('speak').text === 'So said the keeper.', 'an old answer from the voice changes nothing');
    msgs.length = 0;
    window.reader.readAloud();
    ok(last('speakStop') && /Play/.test(document.querySelector('.r-aloud').textContent), 'Read Aloud again pauses');
    var stopB = document.querySelector('.r-aloud [aria-label="Stop reading aloud"]');
    if (stopB) stopB.click();
    ok(!document.querySelector('.r-aloud') && (!window.CSS || !CSS.highlights || !CSS.highlights.has('reader-speaking')), 'stop removes the controls and the mark');

    // Notes list.
    window.reader.notebook();
    var list = document.querySelector('.r-panel-list');
    ok(list && /harbour lamp/.test(list.textContent), 'the notes list shows the highlight');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));

    // Search in the book: the panel asks, the core answers, a result opens its page.
    window.reader.search();
    var sp = document.querySelector('.r-panel-search');
    var box = sp && sp.querySelector('input');
    ok(box && document.activeElement === box, 'search opens with the cursor in the box');
    box.value = 'FAR  part of the';
    box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await until(function () { return sp.querySelectorAll('.r-hit').length > 0; }, 3000);
    var hits = Array.prototype.slice.call(sp.querySelectorAll('.r-hit'));
    ok(hits.length === 1, 'one result, matched without regard to case or spacing', hits.length);
    ok(/1 result\./.test(sp.querySelector('.r-search-status').textContent), 'the count is announced', sp.querySelector('.r-search-status').textContent);
    ok(hits[0] && /Result 1 of 1, Chapter 1:/.test(hits[0].getAttribute('aria-label')), 'each result names its chapter for screen readers', hits[0] && hits[0].getAttribute('aria-label'));
    var farPage = pageOfEl(document.getElementById('far'));
    hits[0].click();
    ok(!document.querySelector('.r-panel-search'), 'picking a result closes the panel');
    ok(state().page === farPage && farPage > 0, 'it opens the page with the match', state().page + ' vs ' + farPage);
    ok(!window.CSS || !CSS.highlights || CSS.highlights.has('reader-found'), 'the match is marked on the page');
    window.reader.next();
    ok(!window.CSS || !CSS.highlights || !CSS.highlights.has('reader-found'), 'the mark goes when the page turns');
    window.reader.search();
    sp = document.querySelector('.r-panel-search');
    ok(sp.querySelector('input').value === 'FAR  part of the' && sp.querySelectorAll('.r-hit').length === 1, 'search keeps the last results');
    box = sp.querySelector('input');
    box.value = 'chapter two';
    box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await until(function () { return sp.querySelectorAll('.r-hit').length > 1; }, 3000);
    var other = Array.prototype.slice.call(sp.querySelectorAll('.r-hit')).filter(function (b) { return /^Result \d+ of \d+, Chapter 2:/.test(b.getAttribute('aria-label')); })[0];
    ok(!!other, 'results from other chapters are listed under their chapter');
    msgs.length = 0;
    if (other) other.click();
    var go = last('goto');
    ok(go && go.spine === 1, 'a result in another chapter asks the app to open it', JSON.stringify(go));
    var waitKey = Object.keys(sessionStorage).filter(function (k) { return k.indexOf('reader-find:') === 0; })[0];
    ok(waitKey && waitKey.length > 13 && /"hit"/.test(sessionStorage.getItem(waitKey) || ''), 'the result waits for that chapter to open, kept for this book', waitKey);
    if (waitKey) sessionStorage.removeItem(waitKey);
    // One letter is not searched; typing waits for a pause and asks once.
    window.reader.search();
    sp = document.querySelector('.r-panel-search');
    box = sp.querySelector('input');
    msgs.length = 0;
    box.value = 'k';
    box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    ok(!last('search') && /at least two letters/.test(sp.textContent), 'one letter asks for two', sp.querySelector('.r-search-status').textContent);
    ['ke', 'kee', 'keep'].forEach(function (v) { box.value = v; box.dispatchEvent(new Event('input', { bubbles: true })); });
    await wait(150);
    ok(!last('search'), 'nothing is asked while typing');
    await until(function () { return last('search'); }, 2000);
    ok(msgs.filter(function (m) { return m.type === 'search'; }).length === 1 && last('search').query === 'keep', 'one question after the pause, with the last words', JSON.stringify(msgs.filter(function (m) { return m.type === 'search'; })));
    await until(function () { return sp.querySelectorAll('.r-hit').length > 0; }, 3000);
    // Results are buttons the keyboard reaches; Escape gives the focus back.
    var firstHit = sp.querySelector('.r-hit');
    ok(firstHit && firstHit.localName === 'button' && firstHit.type === 'button', 'results are buttons');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    box.value = 'zebra';
    window.reader.search();
    sp = document.querySelector('.r-panel-search');
    box = sp.querySelector('input');
    box.value = 'xylophone quartz';
    box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await until(function () { return /No results/.test(sp.textContent); }, 3000);
    ok(/No results for/.test(sp.textContent), 'no results says so');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    ok(!document.querySelector('.r-panel-search'), 'Escape closes search');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'f', ctrlKey: true, bubbles: true }));
    ok(!!document.querySelector('.r-panel-search'), 'Ctrl+F opens search');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    window.reader.goTo(0);

    // Text settings: the panel shows the core's values, sends changes, keeps the place.
    var firstP = document.querySelector('body > p, body p');
    ok(getComputedStyle(firstP).textIndent === '28.5px', "the book's own styles apply", getComputedStyle(firstP).textIndent);
    window.reader.goTo(0.5);
    var before = state().progression;
    window.reader.typography();
    var tp = document.querySelector('.r-panel-type');
    ok(!!tp && tp.getAttribute('role') === 'dialog' && tp.getAttribute('aria-label') === 'Text settings', 'Aa opens the text settings');
    ok(/100\u202f%/.test(tp.querySelector('.r-size-value').textContent), 'the size shows as 100 %', tp.querySelector('.r-size-value').textContent);
    var pressed = function (label) {
      return Array.prototype.slice.call(tp.querySelectorAll('[aria-pressed="true"]')).map(function (b) { return b.textContent; }).join(',');
    };
    ok(pressed() === 'Book,Normal,Normal,Justified', 'the current choices are pressed', pressed());
    msgs.length = 0;
    tp.querySelector('.r-larger').click();
    var sent = last('settings');
    ok(sent && /^font_size=20;font=book;line_height=1.5;margin=24;justify=1;hyphenate=1;publisher=1$/.test(sent.value), 'a step larger is 5 %', sent && sent.value);
    await until(function () { return parseFloat(getComputedStyle(document.body).fontSize) === 20; }, 3000);
    ok(parseFloat(getComputedStyle(document.body).fontSize) === 20, 'the page gets the new size without a reload', getComputedStyle(document.body).fontSize);
    ok(Math.abs(state().progression - before) < 0.08, 'the place is kept', before.toFixed(3) + ' -> ' + state().progression.toFixed(3));
    var sansBtn = Array.prototype.filter.call(tp.querySelectorAll('.r-seg-btn'), function (b) { return b.textContent === 'Sans'; })[0];
    sansBtn.focus();
    sansBtn.click();
    await until(function () { return /system-ui/.test(getComputedStyle(firstP).fontFamily); }, 3000);
    ok(/system-ui/.test(getComputedStyle(firstP).fontFamily), 'Sans sets the text in a sans face', getComputedStyle(firstP).fontFamily);
    ok(document.activeElement === sansBtn && sansBtn.getAttribute('aria-pressed') === 'true', 'the pressed choice keeps the focus and says it is on', document.activeElement && document.activeElement.textContent);
    var big = tp.querySelector('.r-larger');
    msgs.length = 0;
    big.click(); big.click(); big.click();
    ok(/font_size=23/.test(last('settings').value) && /121/.test(tp.querySelector('.r-size-value').textContent), 'three quick taps are three steps', last('settings').value);
    tp.querySelector('.r-smaller').click(); tp.querySelector('.r-smaller').click();
    await until(function () { return parseFloat(getComputedStyle(document.body).fontSize) === 21; }, 3000);
    ok(parseFloat(getComputedStyle(document.body).fontSize) === 21, 'the page ends at the last size asked for', getComputedStyle(document.body).fontSize);
    var pubBox = tp.querySelector('.r-check input');
    pubBox.click();
    await until(function () { return getComputedStyle(firstP).textIndent === '0px'; }, 3000);
    ok(getComputedStyle(firstP).textIndent === '0px', "publisher styles off drops the book's own styles", getComputedStyle(firstP).textIndent);
    ok(/publisher=0/.test(last('settings').value), 'and says so to the app');
    var leftBtn = Array.prototype.filter.call(tp.querySelectorAll('.r-seg-btn'), function (b) { return b.textContent === 'Left'; })[0];
    leftBtn.click();
    await until(function () { return getComputedStyle(firstP).textAlign === 'start' || getComputedStyle(firstP).textAlign === 'left'; }, 3000);
    ok(/start|left/.test(getComputedStyle(firstP).textAlign), 'Left aligns the text left', getComputedStyle(firstP).textAlign);
    ok(/hyphenate=0/.test(last('settings').value), 'left-aligned text is not hyphenated');
    document.dispatchEvent(new KeyboardEvent('keydown', { key: '=', ctrlKey: true, bubbles: true }));
    ok(/font_size=22/.test(last('settings').value), 'Ctrl+= is a step larger', last('settings').value);
    // Reopened, the panel shows what the page now uses.
    var relaxed = Array.prototype.filter.call(tp.querySelectorAll('.r-seg-btn'), function (b) { return b.textContent === 'Relaxed'; })[0];
    relaxed.click();
    await until(function () { return parseFloat(getComputedStyle(document.body).lineHeight) / parseFloat(getComputedStyle(document.body).fontSize) > 1.7; }, 3000);
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    window.reader.typography();
    tp = document.querySelector('.r-panel-type');
    ok(pressed() === 'Sans,Relaxed,Normal,Left' && !tp.querySelector('.r-check input').checked, 'reopened, it shows the current settings', pressed());
    // Every control has a name for screen readers.
    var unnamed = Array.prototype.filter.call(tp.querySelectorAll('button, input'), function (b) {
      return !(b.getAttribute('aria-label') || b.textContent.trim() || (b.closest('label') && b.closest('label').textContent.trim()));
    });
    ok(unnamed.length === 0, 'every control is named', unnamed.length);
    ok(tp.querySelectorAll('[role="group"][aria-labelledby]').length === 5, 'each row of choices is a named group', tp.querySelectorAll('[role="group"]').length);
    tp.querySelector('.r-head .r-btn').click(); // Default
    await until(function () { return getComputedStyle(firstP).textIndent !== '0px' && parseFloat(getComputedStyle(document.body).fontSize) === 19; }, 3000);
    ok(last('settings').value === 'font_size=19;font=book;line_height=1.5;margin=24;justify=1;hyphenate=1;publisher=1', 'Default brings everything back', last('settings').value);
    ok(getComputedStyle(firstP).textIndent !== '0px', "and the book's styles with it");
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    ok(!document.querySelector('.r-panel-type'), 'Escape closes the text settings');
    // At the smallest size, smaller does nothing (and says it can't).
    await fetch('/__test/settings', { method: 'POST', body: 'font_size=9.5' });
    window.reader.restyle();
    await until(function () { return parseFloat(getComputedStyle(document.body).fontSize) === 9.5; }, 3000);
    window.reader.typography();
    tp = document.querySelector('.r-panel-type');
    msgs.length = 0;
    tp.querySelector('.r-smaller').click();
    ok(!last('settings') && tp.querySelector('.r-smaller').getAttribute('aria-disabled') === 'true' && /50/.test(tp.querySelector('.r-size-value').textContent), 'at 50 % smaller does nothing', tp.querySelector('.r-size-value').textContent);
    tp.querySelector('.r-head .r-btn').click(); // Default
    await until(function () { return parseFloat(getComputedStyle(document.body).fontSize) === 19; }, 3000);
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    window.reader.goTo(0);

    // Performance: turning 200 pages back and forth stays fast.
    var t0 = performance.now();
    for (var k = 0; k < 100; k++) { window.reader.next(); window.reader.prev(); }
    var per = (performance.now() - t0) / 200;
    ok(per < 8, 'a page turn takes under 8 ms', per.toFixed(2) + ' ms');

    // Past the chapter's last page the next chapter comes in place: no reload, no blank page.
    window.reader.goTo(0.9999);
    await wait(400); // the neighbours are read ahead
    window.__e2eSamePage = true;
    msgs.length = 0;
    var t1 = performance.now();
    window.reader.next();
    var swapMs = performance.now() - t1;
    ok(/ch2\.xhtml$/.test(location.pathname), 'the next chapter comes in at the chapter end', location.pathname);
    ok(window.__e2eSamePage === true, 'the page was not reloaded for it');
    var types = msgs.map(function (m) { return m.type + (m.swapped ? '+swapped' : ''); }).join(',');
    ok(/boundary\+swapped.*ready/.test(types), 'the app hears the swap, then ready', types);
    ok(document.getElementById('top') && !document.getElementById('hl'), 'only chapter two\'s text is shown');
    ok(state().page === 0, 'chapter two starts at its first page', JSON.stringify(state()));
    ok(swapMs < 50, 'the chapter swap takes under 50 ms', swapMs.toFixed(1) + ' ms');
    await wait(400);
    window.reader.prev();
    var st2 = state();
    ok(/ch1\.xhtml$/.test(location.pathname) && st2.page === st2.pages - 1, 'turning back returns to chapter one\'s last page', location.pathname + ' ' + JSON.stringify(st2));
    ok(document.getElementById('hl') && !document.getElementById('top'), 'chapter one\'s text is back');

    // Read aloud goes on into the next chapter, and the page follows the voice.
    window.reader.goTo(0.97);
    await wait(100);
    window.reader.readAloud();
    var guard = 0, crossed = false;
    while (guard++ < 400) {
      var cur = last('speak');
      if (/ch2\.xhtml$/.test(location.pathname) && cur && cur.text === 'Chapter Two') { crossed = true; break; }
      window.reader.spoken(cur && cur.value);
    }
    ok(crossed, 'reading aloud goes on into the next chapter', location.pathname + ' ' + JSON.stringify(last('speak')));
    ok(state().page === 0, 'showing the sentence being read', JSON.stringify(state()));
    var stop2 = document.querySelector('.r-aloud [aria-label="Stop reading aloud"]');
    if (stop2) stop2.click();
    await wait(400);
    window.reader.prev();
    ok(/ch1\.xhtml$/.test(location.pathname), 'back in chapter one', location.pathname);

    // Publisher styles off stay off when the next chapter comes in, and its own sheet too.
    await fetch('/__test/settings', { method: 'POST', body: 'publisher=0' });
    window.reader.restyle();
    var p1 = function () { return document.querySelector('body p'); };
    await until(function () { return getComputedStyle(p1()).textIndent === '0px'; }, 3000);
    window.reader.goTo(0.9999);
    await wait(400);
    window.reader.next();
    ok(/ch2\.xhtml$/.test(location.pathname), 'on to chapter two again', location.pathname);
    ok(getComputedStyle(p1()).textIndent === '0px', "publisher styles stay off in the next chapter", getComputedStyle(p1()).textIndent);
    await fetch('/__test/settings', { method: 'POST', body: 'publisher=1' });
    window.reader.restyle();
    await until(function () { return getComputedStyle(p1()).textIndent !== '0px'; }, 3000);
    ok(getComputedStyle(p1()).textIndent !== '0px', "and come back on there");

    // At the end of the book, reading aloud stops and says so.
    window.reader.goTo(0.99);
    await wait(100);
    window.reader.readAloud();
    for (var g = 0; g < 100 && !/End of the book/.test((document.querySelector('.r-aloud') || {}).textContent || ''); g++) window.reader.spoken(last('speak') && last('speak').value);
    ok(/End of the book/.test((document.querySelector('.r-aloud') || {}).textContent || ''), 'the end of the book stops reading aloud and says so');
  }

  function finish() {
    var result = failures.length ? 'FAIL ' + passed + ' passed, ' + failures.length + ' failed:\n- ' + failures.join('\n- ') : 'PASS ' + passed + ' checks';
    fetch('/__test/result', { method: 'POST', body: result });
  }

  window.addEventListener('error', function (e) { failures.push('script error: ' + e.message); });
  document.addEventListener('DOMContentLoaded', function () {
    run().catch(function (e) { failures.push('exception: ' + (e && e.stack || e)); }).then(finish);
  });
})();
