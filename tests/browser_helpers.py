"""Helpers shared by browser.py and the files in browser_checks/."""
import time

TIMEOUT = 12000

def wait_shown(locator):
    """locator.wait_for(), without its half-second blind spot.

    Playwright looks after about 0, 20, 70, 170, 270 and then 770 ms. React reveals a lazily
    loaded screen after some 300 ms, so most waits for one last until 770. This looks every
    20 ms for the first second and leaves the verdict, within the same limit, to wait_for().

    Whatever follows runs up to half a second sooner. Before asserting that something is
    absent, wait for what would have brought it.
    """
    start = time.monotonic()
    elapsed = lambda: (time.monotonic() - start) * 1000
    while not locator.is_visible() and elapsed() < 1000:
        locator.page.wait_for_timeout(20)
    locator.wait_for(timeout=TIMEOUT - elapsed())

def check_width(page):
    widths = page.locator('dialog[open]').evaluate_all('ds => ds.map(d => [d.clientWidth,d.scrollWidth])')
    assert widths and all(a >= b for a,b in widths), widths
