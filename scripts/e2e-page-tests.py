#!/usr/bin/env python3
"""End-to-end tests of the reader page in a real browser engine (headless Chrome).

Builds a small test book, serves it through the core (core/examples/e2e_server.rs, which plays
the app and syncs highlights to a second device), opens a chapter in headless Chrome and waits
for reader-js/tests/e2e.js to report. Standard library only; no downloads.

    python3 scripts/e2e-page-tests.py            # Chrome found automatically, or CHROME=/path
"""
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

CONTAINER = """<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"""

OPF = """<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="id">urn:uuid:00000000-0000-4000-8000-0000000000e2</dc:identifier>
    <dc:title>End to end</dc:title><dc:language>en</dc:language>
  </metadata>
  <manifest>
    <item id="ch1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
    <item id="ch2" href="ch2.xhtml" media-type="application/xhtml+xml"/>
    <item id="notes" href="notes.xhtml" media-type="application/xhtml+xml"/>
    <item id="css" href="book.css" media-type="text/css"/>
  </manifest>
  <spine><itemref idref="ch1"/><itemref idref="ch2"/><itemref idref="notes" linear="no"/></spine>
</package>"""

WORDS = ("the keeper lamp harbour evening light stone river quiet window letter morning garden "
         "winter bridge voice paper storm island road and of a to in was had never long after").split()


def text(n, seed):
    out, x = [], seed
    for i in range(n):
        x = (x * 1103515245 + 12345) % 2**31
        out.append(WORDS[x % len(WORDS)])
    return " ".join(out).capitalize() + "."


def chapter(body):
    return ('<?xml version="1.0" encoding="utf-8"?>\n<html xmlns="http://www.w3.org/1999/xhtml" '
            'xmlns:epub="http://www.idpf.org/2007/ops"><head><title>t</title><link rel="stylesheet" type="text/css" href="book.css"/></head><body>'
            + body + '</body></html>')


def build_book(path):
    paras = "".join(f"<p>{text(90, i)}</p>" for i in range(40))
    ch1 = chapter(
        '<h1>Chapter One</h1>'
        '<p>It was white.<a epub:type="noteref" id="ref1" href="#fn1">1</a> '
        'So said the keeper.<sup><a id="ref2" href="notes.xhtml#n2">2</a></sup> '
        'See <a id="jump" href="#far">the far part</a> or <a id="other" href="ch2.xhtml#top">chapter two</a>.</p>'
        '<p id="hl">By the harbour lamp the evening was quiet.</p>'
        '<script>window.__evil = 1;</script><img src="missing.png" alt="" onerror="window.__evil2 = 1"/>'
        + paras +
        '<p id="far">The far part of the chapter.</p>' + paras[:2000] +
        '<aside epub:type="footnote" id="fn1"><p><a href="#ref1">↩</a> On the whiteness of the whale.</p></aside>')
    ch2 = chapter('<h1 id="top">Chapter Two</h1>' + "".join(f"<p>{text(60, 100 + i)}</p>" for i in range(5)))
    notes = chapter('<p id="n2"><a href="ch1.xhtml#ref2">2</a>. A note kept in another file.</p>')
    with zipfile.ZipFile(path, "w") as z:
        z.writestr(zipfile.ZipInfo("mimetype"), "application/epub+zip")
        z.writestr("META-INF/container.xml", CONTAINER)
        z.writestr("OEBPS/content.opf", OPF)
        z.writestr("OEBPS/ch1.xhtml", ch1)
        # The book's own style: the text settings' "Publisher styles" switch turns it off.
        z.writestr("OEBPS/book.css", "p { text-indent: 1.5em; }")
        z.writestr("OEBPS/ch2.xhtml", ch2)
        z.writestr("OEBPS/notes.xhtml", notes)


def find_chrome():
    if os.environ.get("CHROME"):
        return os.environ["CHROME"]
    for c in ["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
              "/Applications/Chromium.app/Contents/MacOS/Chromium"]:
        if os.path.exists(c):
            return c
    for name in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "chrome", "msedge"]:
        p = shutil.which(name)
        if p:
            return p
    return None


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def main():
    chrome = find_chrome()
    if not chrome:
        print("No Chrome or Chromium found; set CHROME=/path/to/chrome")
        return 2
    subprocess.run(["cargo", "build", "--quiet", "--release", "--example", "e2e_server"],
                   cwd=os.path.join(ROOT, "core"), check=True)
    exe = os.path.join(ROOT, "core", "target", "release", "examples",
                       "e2e_server.exe" if os.name == "nt" else "e2e_server")
    work = tempfile.mkdtemp(prefix="ur-e2e-")
    book = os.path.join(work, "e2e.epub")
    build_book(book)
    port = free_port()
    server = subprocess.Popen([exe, book, str(port), work, os.path.join(ROOT, "reader-js", "tests", "e2e.js")],
                              stdout=subprocess.PIPE, text=True)
    server.stdout.readline()  # "listening on …"
    browser = subprocess.Popen([chrome, "--headless=new", "--disable-gpu", "--no-first-run",
                                "--no-default-browser-check", "--disable-extensions",
                                f"--user-data-dir={os.path.join(work, 'profile')}",
                                "--window-size=800,600", f"http://127.0.0.1:{port}/OEBPS/ch1.xhtml"],
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        out, _ = server.communicate(timeout=90)
        code = server.returncode
    except subprocess.TimeoutExpired:
        server.kill()
        out, code = "FAIL: the page never reported (timeout)", 1
    finally:
        browser.kill()
        browser.wait()
    print(out.strip())
    shutil.rmtree(work, ignore_errors=True)
    return code


if __name__ == "__main__":
    sys.exit(main())
