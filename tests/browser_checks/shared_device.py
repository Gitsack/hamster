"""What one member left on the screen, when another one signs in elsewhere in the same browser.

This tab never hears of it, as with blocked storage. Continue playing, what plays next in a show,
the number beside Requests and answers that are already open wait for the server in every case:
on the next page, and before anything is drawn when someone comes back to the tab.
"""
from urllib.parse import urlsplit

from browser_checks.account_switch import BROWSER, Shared, account, row, settle, uid
from browser_checks.notice_loading import WATCH, still
from browser_checks.request_notices import reveal
from browser_checks.saved_answers import DEAF, SIZES, STALE, Server, go, signed_in

BASE = 'http://127.0.0.1:43337/?qa=shared-'
SHOW = uid(300)
PAGES = {'dashboard': 'tools/overview', 'show': 'tvshows/' + SHOW, 'My requests': 'requests'}
# Sam is at episode 4 of the show that both watch, Kim at episode 2. Sam has 3 answers, Kim 2.
PLACE = dict(sam=4, kim=2)

# No engine lets a test hide a tab, so this says it is. Looks before the page hears of the
# return, like the first frame, and at every frame and change after that. Whatever is hidden
# with CSS is hidden from screen readers too, and `inert` covers the keyboard.
SCREEN = """(() => {
let shown = window.name === 'behind' ? 'hidden' : 'visible'
Object.defineProperty(Document.prototype, 'visibilityState', {get: () => shown})
Object.defineProperty(Document.prototype, 'hidden', {get: () => shown === 'hidden'})
const places = {
    'Continue playing': ['.home-continue, .home-continue button', /Sam/],
    'Next up': ['.episode-upcoming, .show-play button', /E04/],
    'Requests badge': ['.notice-badge', /^3/],
    'Answers': ['.request-notices :is(li, li button, [role=status])', /Sam |3 new/],
    'My requests': ['.watchlist > ul :is(li, button)', /Sam /]}
window.personal = () => Object.entries(places).filter(([, [where, what]]) =>
    [...document.querySelectorAll(where)].some(e => e.checkVisibility({visibilityProperty: true}) &&
        [e.innerText, e.ariaLabel, e.title].some(text => what.test(text?.trim())))).map(([name]) => name)
window.seen = []
// Until this event, the browser still shows the page before. It comes ahead of the app's own.
addEventListener('hashchange', () => { if (window.arriving) window.seen = []; window.arriving = false })
const look = () => {
    if (shown === 'hidden') return
    for (const name of window.personal()) if (!window.seen.includes(name)) window.seen.push(name)
    if (/%s/.test(document.body?.innerText)) window.seen.push('error')
}
window.screen_ = state => {
    shown = state
    look()
    document.dispatchEvent(new Event('visibilitychange', {bubbles: true}))
    look()
}
const frame = () => { look(); requestAnimationFrame(frame) }
frame()
new MutationObserver(look).observe(document, {subtree: true, childList: true, characterData: true, attributes: true})
// Every answer takes a while, so nothing on the page can know yet.
const real = fetch
window.fetch = async (...a) => {
    const answer = await real(...a)
    if (window.late) await new Promise(done => setTimeout(done, window.late))
    return answer
}
})()""" % STALE

class Home(Server):
    """With something to go on with."""
    def __init__(self):
        super().__init__()
        self.items['sam'].append(row(3, 'movie', 'Sam Third'))
        self.asked['sam'] = list(self.items['sam'])

    def watching(self, user):
        n, title = PLACE[user], user.title()
        common = dict(subtitle='', art=None, start=0, transcode=False, duration=2700)
        film = dict(common, id=uid(310 + n), itemId=uid(310 + n), kind='movie', section='movies', start=60,
            title=title + ' Film', at='2026-01-01T20:00:00Z')
        episode = dict(common, id=uid(320 + n), itemId=SHOW, kind='episode', section='tvshows', show='Shared Show',
            title=f'{title} Tide', seasonNumber=1, episodeNumber=n, at='2026-01-02T20:00:00Z')
        return [film], [episode]

    def answer(self, route, user):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path in self.lost:
            return route.fulfill(status=503, body='')
        if user and route.request.method == 'GET':
            if path in ('user/resume', 'user/next'):
                return route.fulfill(json=self.watching(user)[path == 'user/next'])
            show = dict(id=SHOW, title='Shared Show', year=2020, genres=[], hasFile=True)
            if path == 'tvshows':
                return route.fulfill(json=[show])
            if path == 'tvshows/' + SHOW:
                return route.fulfill(json=dict(show, seasons=[dict(seasonNumber=1, episodes=[dict(id=uid(330 + n),
                    episodeNumber=n, title=f'Part {n}', hasFile=True, episodeFileId=uid(320 + n)) for n in range(1, 7)])]))
            if path.startswith('user/watched'):
                return route.fulfill(json=[])
        super().answer(route, user)

def check_shared_device(page):
    page.goto('about:blank')
    browser, cookies = page.context.browser, page.context.storage_state()
    every, home = list(PAGES), ['dashboard']
    # What does not depend on the screen or the page runs once.
    runs = {next_page: (every, home), return_: (every, home), no_answer: (['dashboard', 'show'], []), no_connection: (home, []),
        own_return: (every, home), own_session: (home, []), quiet: (home, []), behind: (home, [])}
    for run, pages in runs.items():
        for (size, viewport), names in zip(SIZES.items(), pages):
            for name in names:
                state = Home()
                context = browser.new_context(storage_state=cookies, viewport=viewport)
                for script in (BROWSER, WATCH):
                    context.add_init_script(script)
                context.route('**/api/v1/**', state.handle)
                tab, broken = context.new_page(), []
                for script in (DEAF, SCREEN):
                    tab.add_init_script(script)
                tab.set_default_timeout(12000)
                tab.on('pageerror', lambda e: broken.append(str(e)))
                try:
                    run(tab, state, name)
                    assert not broken, broken
                except Exception as error:
                    raise AssertionError(f'{run.__name__}, {name}, {size}') from error
                finally:
                    context.close()

def expected(name):
    return {'dashboard': ['Continue playing', 'Requests badge', 'Answers'], 'show': ['Next up', 'Requests badge'],
        'My requests': ['Requests badge', 'Answers', 'My requests']}[name]
def sams(tab, name):
    """The control: this is what the checks below look for."""
    if name != 'show':
        reveal(tab)
    tab.wait_for_function('want => String(personal()) === String(want)', arg=expected(name))
def open_(tab, name):
    """All of it is saved, and on the screen."""
    tab.goto(BASE + name.replace(' ', '-') + '#/' + PAGES[name])
    sams(tab, name)
    settle(tab)
def leave(tab):
    tab.evaluate("screen_('hidden')")
def forget(tab):
    tab.evaluate('window.seen = []')
def back(tab):
    tab.evaluate("() => { window.seen = []; screen_('visible') }")
def nothing(tab):
    settle(tab)
    assert tab.evaluate('window.seen') == [], tab.evaluate('window.seen')
    # Not for a screen reader or the keyboard either.
    assert not tab.get_by_role('listitem').filter(has_text='Sam ').count()
    assert not tab.get_by_role('button', name='Sam ').count()
    assert not tab.locator('[data-unverified=true]:not([inert])').count()
def kims(tab, name):
    account(tab, 'kim').wait_for(state='attached')
    if name != 'My requests':
        go(tab, PAGES[name])  # The title that Sam had open is closed.
    if name == 'show':
        tab.locator('.show-play button', has_text='E02').wait_for()
    else:
        reveal(tab)
        tab.locator('.request-notices li').get_by_text('Kim Secret', exact=True).wait_for()
    if name == 'dashboard':
        tab.locator('.home-continue').get_by_text('Kim Film').wait_for()
    assert tab.evaluate('window.seen') == [], tab.evaluate('window.seen')
def release(tab, state):
    for _ in range(50):
        if state.held:
            break
        tab.wait_for_timeout(100)
    assert state.release()
def asked(state):
    return sum(entry[1] == 'GET me' for entry in state.log)

def boxes(tab):
    still(tab)
    return tab.evaluate("""[...document.querySelectorAll('main :is(h1, h2, li, .request-notices, .detail-strip,'
        + ' .show-play, .episode-upcoming, .episode-list), .notice-badge')].map(e => [e.className || e.localName,
        ...['x', 'y', 'width', 'height'].map(k => Math.round(e.getBoundingClientRect()[k]))])""")
def unmoved(tab, before):
    settle(tab)
    shift, after = tab.evaluate('window.shift'), boxes(tab)
    assert after == before and shift < 0.001, (shift, [pair for pair in zip(before, after) if pair[0] != pair[1]])

def next_page(tab, state, name):
    open_(tab, name)
    go(tab, 'tools/account')
    tab.locator('.push-settings').wait_for()
    settle(tab)
    signed_in(state, 'kim')
    tab.evaluate('window.late = 600')
    tab.evaluate('window.arriving = true')
    go(tab, PAGES[name])
    tab.wait_for_function('!window.arriving')
    nothing(tab)
    kims(tab, name)

def return_(tab, state, name):
    open_(tab, name)
    before = boxes(tab)
    leave(tab)
    signed_in(state, 'kim')
    tab.evaluate('window.late = 600')
    back(tab)
    nothing(tab)
    unmoved(tab, before)
    kims(tab, name)

def no_answer(tab, state, name):
    """Hidden, then said, and tried again from the keyboard. It was still Sam."""
    open_(tab, name)
    before = boxes(tab)
    leave(tab)
    tab.clock.install()
    state.hold = ['GET me']
    back(tab)
    nothing(tab)
    tab.clock.run_for(10500)
    if name == 'show':
        # Without anyone's place, the main button is the one that everyone gets.
        tab.get_by_role('button', name='Play all Shared Show').wait_for()
        retry = tab.locator('.episode-upcoming', has_text='Couldn’t load what’s next')
    elif name == 'dashboard':
        retry = tab.get_by_role('button', name='Retry Continue playing')
    else:
        retry = tab.locator('.request-notices').get_by_role('button', name='Retry')
    retry.wait_for()
    nothing(tab)
    if name == 'dashboard':
        unmoved(tab, before)
    assert tab.evaluate('document.documentElement.scrollWidth <= innerWidth')
    retry.focus()
    state.hold = ['GET me']
    tab.keyboard.press('Enter')
    settle(tab)
    calls = asked(state)
    tab.keyboard.press('Enter')
    settle(tab)
    assert asked(state) == calls, 'Asked twice at once'
    assert retry.evaluate('e => e === document.activeElement') and retry.get_attribute('aria-disabled') == 'true', (
        retry.evaluate('e => e.outerHTML'), tab.evaluate('document.activeElement.outerHTML.slice(0, 500)'), state.log[-9:])
    nothing(tab)
    release(tab, state)
    sams(tab, name)
    assert not retry.count()
    if name == 'show':
        tab.evaluate('window.shift = 0')  # The main button has another width in between.
    unmoved(tab, before)
    tab.wait_for_function('document.activeElement !== document.body')

def no_connection(tab, state, name):
    open_(tab, name)
    leave(tab)
    tab.context.unroute('**/api/v1/**', state.handle)
    tab.context.route('**/api/v1/**', lambda route: route.abort('connectionfailed'))
    back(tab)
    tab.get_by_text('Couldn’t load').first.wait_for()
    nothing(tab)
    # Goes on by itself.
    tab.context.unroute('**/api/v1/**')
    tab.context.route('**/api/v1/**', state.handle)
    tab.evaluate("dispatchEvent(new Event('offline')); dispatchEvent(new Event('online'))")
    sams(tab, name)
    settle(tab)
    # The title itself has its own message, as before.
    assert not tab.locator('.request-notices, .detail-strip, .episode-list, .watchlist').get_by_text('Couldn’t').count()

def own_return(tab, state, name):
    """The usual case. Everything is where it was, the keyboard as well."""
    open_(tab, name)
    if name == 'My requests':
        tab.get_by_label('Filter titles').fill('Sam')
        settle(tab)
    focused = tab.locator({'dashboard': '.home-continue .resume-title', 'show': '.show-play button',
        'My requests': '.request-notices li button.icon'}[name]).first
    focused.focus()  # Scrolls there on a phone.
    before = boxes(tab)
    for held in (True, False):
        focused.focus()
        leave(tab)
        calls = asked(state)
        state.hold = ['GET me'] if held else []
        back(tab)
        if held:
            nothing(tab)
            unmoved(tab, before)
            tab.keyboard.press('Enter')  # Nothing to press yet.
            release(tab, state)
        sams(tab, name)
        assert focused.evaluate('e => e === document.activeElement'), tab.evaluate('document.activeElement.outerHTML')
        unmoved(tab, before)
        assert asked(state) == calls + 1, state.log[-20:]
    if name == 'My requests':
        assert tab.get_by_label('Filter titles').input_value() == 'Sam'
    # Someone who already went on to something else stays there.
    focused.focus()
    leave(tab)
    state.hold = ['GET me']
    back(tab)
    settle(tab)
    other = tab.locator({'dashboard': 'main a:visible', 'show': '.episode-list button:visible',
        'My requests': 'a[href="#/tools/overview"]:visible'}[name]).last
    other.focus()
    release(tab, state)
    sams(tab, name)
    assert other.evaluate('e => e === document.activeElement'), tab.evaluate('document.activeElement.outerHTML.slice(0, 500)')

def own_session(tab, state, name):
    """Sam signed in again elsewhere. That is refused once, and goes on without an error."""
    open_(tab, name)
    leave(tab)
    signed_in(state, 'sam')
    calls = len(state.log)
    back(tab)
    sams(tab, name)
    settle(tab)
    settle(tab)
    assert 'error' not in tab.evaluate('window.seen')
    assert any(entry[-1] == 412 for entry in state.log[calls:]), 'The control: the session was refused'
    assert len(state.log) - calls < 40, state.log[calls:]

def quiet(tab, state, name):
    """One question for each page and each return. None by itself, and none for a filter."""
    open_(tab, name)
    tab.clock.install()
    leave(tab)
    calls = asked(state)
    for _ in range(3):
        tab.clock.fast_forward(60000)
        settle(tab)
    assert asked(state) == calls, 'Asked while nobody is looking'
    back(tab)
    sams(tab, name)
    forget(tab)
    tab.evaluate("location.hash += '?view=other'")
    sams(tab, name)
    for _ in range(3):
        tab.clock.fast_forward(60000)
        settle(tab)
    assert asked(state) == calls + 1, asked(state) - calls

def behind(tab, state, name):
    """Opened in the background as Sam. By the first time anyone looks, it is Kim's browser."""
    tab.evaluate("window.name = 'behind'")
    tab.goto(BASE + 'behind#/' + PAGES[name])
    tab.locator('.home-continue, .show-play button, .notice-badge').first.wait_for(state='attached')
    settle(tab)
    signed_in(state, 'kim')
    tab.evaluate('window.late = 600')
    back(tab)
    nothing(tab)
    kims(tab, name)
