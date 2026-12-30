"""Slow, failed and empty answers about requests: always said, never in the way, nothing moves."""
from urllib.parse import urlsplit

from browser_checks.account_switch import Reply
from browser_checks.request_notices import reveal, row, server, uid

BASE = 'http://127.0.0.1:43337/?qa=loading'
FAILED = 'Couldn’t load new answers'
SIZES = dict(desktop=dict(viewport=dict(width=1280, height=845)),
    phone=dict(viewport=dict(width=390, height=844), is_mobile=True, has_touch=True),
    small=dict(viewport=dict(width=320, height=700), is_mobile=True, has_touch=True))

# Every control and heading with its place on the page, plus what Chromium counts as layout shift.
WATCH = """window.shift = 0
new PerformanceObserver(list => list.getEntries().forEach(e => { if (!e.hadRecentInput) {
        window.shift += e.value
        window.moved = e.sources.map(s => s.node?.parentElement?.className + ' ' + s.node?.nodeName + JSON.stringify([s.previousRect, s.currentRect]))} }))
    .observe({type: 'layout-shift', buffered: true})
window.places = () => Object.fromEntries([...document.querySelectorAll(
        'main :is(h1, h2, a, button, input, select, .watch-caption), .tab-bar a, .desktop-sidebar a')]
    .filter(e => (!e.closest('.request-notices') || e.closest('ul, .notice-foot')) && e.getClientRects().length).map(e => {
        const {x, y, width, height} = e.getBoundingClientRect()
        // A play button gets its full name with the answer.
        const name = e.matches('.play-request') ? 'Play' : (e.innerText || e.ariaLabel || e.name || '').split('\\n')[0]
        return [(e.closest('li')?.querySelector('strong')?.innerText ?? '') + ' / ' + name,
            [x, y, width, height].map(Math.round)]}))"""

class Slow:
    """The server of the other checks, with the answers about requests held back or refused."""
    def __init__(self):
        self.state, self.mode, self.held, self.calls = server(), 'ok', [], 0
        self.state.items['sam'].append(row(7, 'movie', 'Quiet Bay', 'declined', reason='A long story. ' * 12, item=False))
        self.state.asked['sam'] = list(self.state.items['sam'])

    def handle(self, route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path == 'me/notices':
            self.calls += 1
            if self.mode == 'hold':
                return self.held.append(route)
            if self.mode == 'fail':
                return route.fulfill(status=500, json=dict(error='No'))
            if self.mode == 'offline':
                return route.abort('connectionfailed')
        if path in ('queue', 'user/resume', 'user/next', 'tonight', 'calendar'):
            return route.fulfill(json=[])
        if path == 'user/profile':
            return route.fulfill(json=dict(librarySorts={}))
        if path == 'dashboard':
            return route.fulfill(json=dict(clients=1, indexers=1, recent=[], shelves={key: dict(owned=3, wanted=0)
                for key in ('movies', 'tvshows', 'albums', 'books', 'artists', 'authors')}))
        # Nothing here may depend on what the real server holds, or how fast it is.
        reply = Reply(route.request)
        self.state.handle(reply)
        route.fulfill(**reply.answer) if reply.answer else route.abort()

    def release(self, mode='ok'):
        self.mode = mode
        held, self.held = self.held, []
        for route in held:
            try:
                self.handle(route)
            except Exception as error:
                assert 'handled' not in str(error), error  # The page gave up on it.

def check_notice_loading(page):
    page.goto('about:blank')
    browser, cookies = page.context.browser, page.context.storage_state()
    for size, options in SIZES.items():
        # What does not depend on the screen runs once, on a phone.
        for run in dict(phone=(slow, failed, empty, hung, newer, playback), small=(slow,)).get(size,
                (slow, failed, empty, playback)):
            context = browser.new_context(storage_state=cookies, **options)
            context.add_init_script(WATCH)
            slowed, broken = Slow(), []
            context.route('**/api/v1/**', slowed.handle)
            tab = context.new_page()
            tab.set_default_timeout(12000)
            tab.on('pageerror', lambda e: broken.append(str(e)))
            try:
                run(tab, slowed)
                assert not broken, broken
                assert tab.evaluate('document.documentElement.scrollWidth <= innerWidth')
            except Exception as error:
                raise AssertionError(run.__name__ + ' on ' + size) from error
            finally:
                context.close()

def line(tab):
    return tab.locator('.request-notices [role=status]')
def said(tab, text):
    line(tab).get_by_text(text).wait_for()
def button(tab, name):
    return tab.locator('.request-notices').get_by_role('button', name=name, exact=True)
def badges(tab):
    return tab.locator('.notice-badge:visible').count()
def visit(tab, route='tools/overview'):
    tab.goto(BASE + '#/' + route)
    said(tab, '')
def still(tab):
    """What is on the page once everything but the notices is there."""
    tab.wait_for_load_state('load')
    before = None
    while before != (before := tab.evaluate('places()')):
        tab.wait_for_timeout(150)
    tab.evaluate('window.shift = 0')
    return before
def unmoved(tab, before):
    tab.wait_for_timeout(150)
    after, shift = tab.evaluate('[places(), shift]')
    moved = {key: (place, after.get(key)) for key, place in before.items() if after.get(key) != place}
    # On the smallest screen the line itself goes from two lines to one inside its box.
    assert not moved and shift < 0.001, (tab.url, shift, moved, tab.evaluate('window.moved'))

def slow(tab, server):
    server.mode = 'hold'
    visit(tab)
    said(tab, 'Checking for new answers')
    assert not badges(tab) and not button(tab, 'Retry').count()
    # The rest of Hamster works meanwhile.
    tab.evaluate("location.hash = '#/tools/account'")
    tab.locator('.push-settings').wait_for()
    tab.evaluate("location.hash = '#/tools/overview'")
    said(tab, 'Checking for new answers')
    before = still(tab)
    server.release()
    said(tab, '6 new answers')
    unmoved(tab, before)
    assert badges(tab) == 1 and not tab.locator('.request-notices li').count()
    reveal(tab)
    button(tab, 'Hide').click()
    unmoved(tab, before)
    # Known answers are part of the first picture when someone comes back.
    tab.evaluate("location.hash = '#/tools/account'")
    tab.locator('.push-settings').wait_for()
    tab.evaluate("location.hash = '#/tools/overview'")
    tab.get_by_role('button', name='Play Night Drive', exact=True).wait_for()

def failed(tab, server):
    server.mode = 'fail'
    visit(tab)
    said(tab, FAILED)
    before = still(tab)
    retry = button(tab, 'Retry')
    retry.focus()
    server.mode = 'hold'
    tab.keyboard.press('Enter')
    said(tab, 'Trying again')
    # Pressing it again starts nothing new, and the keyboard stays where it was.
    calls = server.calls
    tab.keyboard.press('Enter')
    assert retry.get_attribute('aria-disabled') == 'true'
    server.release('offline')
    said(tab, FAILED)
    assert server.calls == calls + 1, server.calls  # The held one was counted again on release.
    assert retry.evaluate('e => e === document.activeElement')
    unmoved(tab, before)
    server.mode = 'ok'
    tab.keyboard.press('Enter')
    said(tab, '6 new answers')
    unmoved(tab, before)
    assert button(tab, 'Show').evaluate('e => e === document.activeElement')
    # A later failure takes nothing away.
    server.mode = 'fail'
    calls = server.calls
    tab.evaluate("document.dispatchEvent(new Event('visibilitychange', {bubbles: true}))")
    tab.wait_for_timeout(300)
    assert server.calls > calls
    said(tab, '6 new answers')

def empty(tab, server):
    server.state.items['sam'] = []
    server.mode = 'fail'
    visit(tab)
    said(tab, FAILED)
    before = still(tab)
    server.mode = 'ok'
    button(tab, 'Retry').focus()
    tab.keyboard.press('Enter')
    said(tab, 'No new answers')
    unmoved(tab, before)
    assert not button(tab, 'Retry').count() and not button(tab, 'Show').count() and not badges(tab)
    assert line(tab).evaluate('e => e === document.activeElement')

def hung(tab, server):
    tab.clock.install()
    server.mode = 'hold'
    visit(tab)
    said(tab, 'Checking for new answers')
    tab.clock.run_for(14000)
    said(tab, 'Checking for new answers')
    tab.clock.run_for(1500)
    said(tab, FAILED)
    # An answer after all that time belongs to nothing any more. The next poll asks again.
    server.release()
    tab.wait_for_timeout(200)
    said(tab, FAILED)
    tab.clock.run_for(61000)
    said(tab, '6 new answers')

def newer(tab, server):
    """More arrives while the list is open."""
    hidden = server.state.items['sam'].pop(0)
    visit(tab)
    reveal(tab)
    titles = tab.locator('.request-notices li strong')
    assert titles.first.inner_text() == 'Harbor Watch'
    before = still(tab)
    server.state.items['sam'].insert(0, hidden)
    tab.evaluate("document.dispatchEvent(new Event('visibilitychange', {bubbles: true}))")
    button(tab, 'Show 1 new').wait_for()
    said(tab, '6 new answers')
    unmoved(tab, before)
    assert titles.first.inner_text() == 'Harbor Watch'
    # Marking all as read means the ones that were on the screen.
    button(tab, 'Mark all read').click()
    said(tab, '1 new answer')
    assert uid(1) not in server.state.reads[-1] and len(server.state.reads[-1]) == 5, server.state.reads
    reveal(tab)
    assert titles.all_text_contents() == ['Night Drive']

def playback(tab, server):
    """My requests: the cards wait for their buttons and reasons without moving."""
    server.mode = 'hold'
    visit(tab, 'requests')
    card = tab.locator('.watchlist > ul > li')
    card.first.wait_for()
    film = card.filter(has_text='Night Drive')
    before = still(tab)
    assert film.get_by_role('button', name='Play', exact=True).is_disabled()
    server.release('fail')
    said(tab, FAILED)
    assert film.get_by_role('button', name='Play', exact=True).is_disabled()
    unmoved(tab, before)
    server.mode = 'ok'
    button(tab, 'Retry').click()
    play = tab.get_by_role('button', name='Play Night Drive', exact=True)
    play.wait_for()
    assert play.is_enabled()
    unmoved(tab, before)
    # The list keeps its rows here too, and does not turn into cards.
    reveal(tab)
    lefts = tab.locator('.request-notices li').evaluate_all('els => els.map(e => e.getBoundingClientRect().left)')
    assert len(lefts) == 4 and len(set(lefts)) == 1, lefts
    button(tab, 'Hide').click()
    reason = card.filter(has_text='Quiet Bay').get_by_role('button', name='A long story.')
    assert reason.get_attribute('aria-expanded') == 'false'
    reason.click()
    assert reason.evaluate("e => e.querySelector('q').scrollHeight <= e.querySelector('q').clientHeight")
    play.click()
    tab.get_by_role('button', name='Pause', exact=True).wait_for()
