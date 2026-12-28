"""Helpers shared by browser.py and the files in browser_checks/."""

def check_width(page):
    widths = page.locator('dialog[open]').evaluate_all('ds => ds.map(d => [d.clientWidth,d.scrollWidth])')
    assert widths and all(a >= b for a,b in widths), widths
