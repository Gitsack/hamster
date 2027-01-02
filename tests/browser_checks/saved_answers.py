"""Saved answers appear on a page only once the server has said that they are still this person's.

The tab never hears that the account changed in another one, as with blocked storage.
"""
from urllib.parse import urlsplit

from browser_checks.account_switch import BROWSER, REASON, Shared, account, look, only, rows, settle, switch
from browser_checks.notice_loading import WATCH, still
from browser_checks.request_notices import reveal

BASE = 'http://127.0.0.1:43337/?qa=saved-'
DEAF = "addEventListener('storage', e => e.stopImmediatePropagation(), true)"
SIZES = dict(desktop=dict(width=1280, height=845), phone=dict(width=390, height=844))
PAGES = {'dashboard': 'tools/overview', 'My requests': 'requests'}
HIDDEN = 'Couldn’t check who is signed in'
LINE = 'Couldn’t load new answers'
STALE = 'Someone signed in or out'

# Looks at every drawn frame and every change. Hidden text is not part of innerText.
SEEN = """window.seen = {sam: 0, stale: 0}
const look = () => {
    const text = [...document.querySelectorAll('.request-notices, .watchlist')].map(e => e.innerText).join(' ')
    if (/Sam (Secret|Second|only)/.test(text)) window.seen.sam++
    if (/%s|Couldn’t/.test(document.body?.innerText)) window.seen.stale++
}
const frame = () => { look(); requestAnimationFrame(frame) }
frame()
new MutationObserver(look).observe(document, {subtree: true, childList: true, characterData: true, attributes: true})""" % STALE

class Server(Shared):
    """With the rest of both pages, so that nothing here depends on the real server."""
    lost = ()

    def answer(self, route, user):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path in self.lost:
            return route.fulfill(status=503, body='')
        if user and path in ('tonight', 'calendar', 'apikeys'):
            return route.fulfill(json=[])
        if user and path == 'dashboard':
            return route.fulfill(json=dict(clients=1, indexers=1, recent=[], shelves={key: dict(owned=3, wanted=0)
                for key in ('movies', 'tvshows', 'albums', 'books', 'artists', 'authors')}))
        super().answer(route, user)

def check_saved_answers(page):
    page.goto('about:blank')
    browser, cookies = page.context.browser, page.context.storage_state()
    for size, viewport in SIZES.items():
        # What does not depend on the screen runs once.
        for run in dict(desktop=(refused_late, hangs, offline, lost, fast, renewed, endless), phone=(refused_late, hangs))[size]:
            for name, route in PAGES.items():
                state = Server()
                context = browser.new_context(storage_state=cookies, viewport=viewport)
                for script in (BROWSER, WATCH, SEEN):
                    context.add_init_script(script)
                context.route('**/api/v1/**', state.handle)
                tab, other, broken = context.new_page(), context.new_page(), []
                tab.add_init_script(DEAF)
                for each in (tab, other):
                    each.set_default_timeout(12000)
                    each.on('pageerror', lambda e: broken.append(str(e)))
                try:
                    run(tab, other, state, name, route)
                    assert not broken, broken
                except Exception as error:
                    raise AssertionError(f'{run.__name__}, {name}, {size}') from error
                finally:
                    context.close()

def seen(tab):
    return tab.evaluate('window.seen')
def forget(tab):
    tab.evaluate('window.seen = {sam: 0, stale: 0}')
def go(tab, route):
    tab.evaluate('route => { location.hash = "#/" + route }', route)
def at_links(tab, name):
    """Sam has seen both pages, and is where the push settings link to them."""
    tab.goto(BASE + name.replace(' ', '-') + '#/requests')
    tab.locator('.watchlist > ul').get_by_text('Sam Second').first.wait_for()
    go(tab, 'tools/overview')
    reveal(tab)
    tab.get_by_text(REASON).wait_for()
    go(tab, 'tools/account')
    tab.locator('.push-settings').wait_for()
    settle(tab)
    forget(tab)
def saved(tab, name):
    """Sam's own answers, in the same place as before."""
    tab.locator('.request-notices li').get_by_text('Sam Secret', exact=True).wait_for()
    if name == 'My requests':
        tab.locator('.watchlist > ul').get_by_text('Sam Second').first.wait_for()
def kims(tab, name):
    account(tab, 'kim').wait_for(state='attached')
    reveal(tab)
    assert rows(tab) == ['Kim Secret', 'Kim Second'], rows(tab)
    if name == 'My requests':
        tab.locator('.watchlist > ul').get_by_text('Kim Second').first.wait_for()
    assert not seen(tab)['sam'], seen(tab)
def nothing(tab):
    settle(tab)
    assert not seen(tab)['sam'], seen(tab)
    # Not for a screen reader or the keyboard either.
    assert not tab.get_by_role('listitem').filter(has_text='Sam ').count()
    assert not tab.locator('[data-unverified=true]:not([inert])').count()

def boxes(tab):
    still(tab)
    return tab.evaluate("""[...document.querySelectorAll('main :is(h1, h2, .request-notices, .request-notices li,'
        + ' .notice-foot, .watch-filters, .watchlist > ul > li)')].map(e => [e.className || e.localName,
        ...['x', 'y', 'width', 'height'].map(k => Math.round(e.getBoundingClientRect()[k]))])""")
def unmoved(tab, before):
    settle(tab)
    shift = tab.evaluate('window.shift')
    after = boxes(tab)
    assert after == before and shift < 0.001, (shift, [pair for pair in zip(before, after) if pair[0] != pair[1]])

def refused_late(tab, other, state, name, route):
    """Kim signs in elsewhere, and every refusal of Sam's session takes its time."""
    at_links(tab, name)
    switch(other, 'kim', 'late-other') if tab.viewport_size['width'] > 600 else signed_in(state, 'kim')
    # Every answer waits, so nothing on the page can know yet.
    tab.evaluate("""() => { const real = fetch
        window.fetch = async (...a) => { const r = await real(...a); await new Promise(go => setTimeout(go, 1200)); return r } }""")
    go(tab, route)
    tab.locator('.request-notices').get_by_text('Checking for new answers').wait_for()
    nothing(tab)
    kims(tab, name)

def signed_in(state, user):
    state.user = user
    state.logins += 1

def hangs(tab, other, state, name, route):
    """No answer to who is signed in. Hidden, then said, and tried again from the keyboard."""
    at_links(tab, name)
    tab.clock.install()
    state.hold = ['GET me']
    go(tab, route)
    tab.locator('.request-notices').get_by_text('Checking for new answers').wait_for()
    nothing(tab)
    assert ('sam', 'GET me/notices') in state.log
    before = boxes(tab)
    tab.clock.run_for(9000)
    assert not tab.get_by_text(LINE).count()
    tab.clock.run_for(1500)
    tab.get_by_text(LINE).wait_for()
    assert tab.get_by_text(HIDDEN).count() == (name == 'My requests')
    nothing(tab)
    # The late answer belongs to a question that was given up.
    state.release()
    nothing(tab)
    retry = tab.locator('.request-notices, .watchlist > [role=alert]').get_by_role('button', name='Retry').last
    retry.focus()
    state.hold = ['GET me']
    tab.keyboard.press('Enter')
    tab.get_by_text('Trying again').last.wait_for()
    asked = state.log.count(('sam', 'GET me'))
    tab.keyboard.press('Enter')
    settle(tab)
    assert state.log.count(('sam', 'GET me')) == asked, 'Asked twice at once'
    assert retry.evaluate('e => e === document.activeElement') and retry.get_attribute('aria-disabled') == 'true'
    nothing(tab)
    assert state.release() == 1
    saved(tab, name)
    assert not tab.get_by_role('button', name='Retry').count()
    if name == 'dashboard':
        unmoved(tab, before)
    tab.wait_for_function("document.activeElement !== document.body")
    assert seen(tab)['sam']  # The control: this is what the checks above look for.

def offline(tab, other, state, name, route):
    at_links(tab, name)
    # Chromium changes the connection here without telling the page.
    tab.context.set_offline(True)
    tab.evaluate("dispatchEvent(new Event('offline'))")
    tab.context.unroute('**/api/v1/**', state.handle)
    go(tab, route)
    tab.get_by_text(LINE).wait_for()
    nothing(tab)
    # Goes on by itself.
    tab.context.route('**/api/v1/**', state.handle)
    tab.context.set_offline(False)
    tab.evaluate("dispatchEvent(new Event('online'))")
    saved(tab, name)
    assert not tab.get_by_role('button', name='Retry').count()

def lost(tab, other, state, name, route):
    """Nothing of the page is answered. One Retry, whichever it is, brings all of it back."""
    at_links(tab, name)
    alerts = tab.locator('.watchlist [role=alert]')
    for button in range(2 if name == 'My requests' else 1):
        go(tab, 'tools/account')
        tab.locator('.push-settings').wait_for()
        state.lost = ('me', 'me/notices', 'me/requests')
        forget(tab)
        go(tab, route)
        tab.get_by_text(LINE).wait_for()
        settle(tab)
        nothing(tab)
        state.lost = ()
        tab.locator('.request-notices, .watchlist > [role=alert]').get_by_role('button', name='Retry').nth(button).click()
        saved(tab, name)
        settle(tab)
        assert not alerts.count(), alerts.all_inner_texts()

def fast(tab, other, state, name, route):
    """The usual case. The list comes back open and nothing around it moves."""
    at_links(tab, name)
    state.hold = ['GET me']
    go(tab, route)
    tab.locator('.request-notices').get_by_text('Checking for new answers').wait_for()
    before = boxes(tab)
    assert state.release() == 1
    saved(tab, name)
    unmoved(tab, before)
    assert state.log.count(('sam', 'GET me')) <= 4, state.log

def renewed(tab, other, state, name, route):
    """Sam gets a new session. Whatever is open goes on without an error, and without asking on and on."""
    at_links(tab, name)
    for place in ('tools/account', route, 'movies'):
        go(tab, place)
        settle(tab)
        forget(tab)
        alerts = tab.locator('[role=alert]').all_inner_texts()
        signed_in(state, 'sam')
        calls = len(state.log)
        look(tab)
        if place == 'tools/account':
            # Visible again, this page only asks for the number beside Requests.
            tab.locator('.push-settings').get_by_role('button', name='Turn on for this device').wait_for()
        if place == route:
            saved(tab, name)
        settle(tab)
        settle(tab)
        assert not seen(tab)['stale'], (place, seen(tab))
        # The film suggestions on the dashboard have no answer here, before and after.
        assert tab.locator('[role=alert]').all_inner_texts() == alerts, (place, alerts)
        assert any(entry[-1] == 412 for entry in state.log[calls:]), 'The control: the session was refused'
        after = len(state.log)
        assert after - calls < 40, state.log[calls:]
        settle(tab)
        assert len(state.log) == after, state.log[after:]
    # Turned away while a page opens, too.
    go(tab, 'tools/account')
    tab.locator('.push-settings').wait_for()
    settle(tab)
    signed_in(state, 'sam')
    forget(tab)
    go(tab, route)
    saved(tab, name)
    settle(tab)
    assert not seen(tab)['stale'], seen(tab)

def endless(tab, other, state, name, route):
    """A server that refuses the very session it names. That has to end somewhere."""
    at_links(tab, name)
    def handle(route):
        if route.request.url.endswith('/api/v1/me') and not route.request.headers.get('x-hamster-session'):
            return state.answer(route, 'sam')
        if route.request.headers.get('x-hamster-session'):
            state.log.append(('sam', 'refused', 412))
            return route.fulfill(status=412, body='')
        state.handle(route)
    tab.context.route('**/api/v1/**', handle)
    calls = len(state.log)
    go(tab, route)
    tab.wait_for_timeout(1000)
    after = len(state.log)
    tab.wait_for_timeout(500)
    assert after - calls < 40 and len(state.log) == after, (after - calls, state.log[after:])
    assert not seen(tab)['sam'], seen(tab)
