"""Someone comes back to a tab. Until the server has said who that is, a cover hides the whole page.

For the same person the page goes on as it was: focus, scrolling, dialogs, what they typed and
what plays. This tab never hears from others, and says itself that it is hidden, see shared_device.
"""
from browser_checks.account_switch import account, settle
from browser_checks.request_notices import files, reveal, row
from browser_checks.saved_answers import signed_in
from browser_checks.shared_device import BASE, PAGES, asked, boxes, go, open_, release, sams, scenarios, unmoved

ACTIVE = "e => e === document.activeElement"
STATUS = 'Hamster Checking who is signed in…'
FAILED = 'Hamster Couldn’t check who is signed in, so this page stays hidden. Retry'

def check_tab_return(page):
    scenarios(page, {same: (list(PAGES), ['dashboard']), someone_else: (list(PAGES), ['show']),
        no_answer: (['dashboard'], ['show']), no_connection: (['dashboard'], []), too_late: (['dashboard'], []),
        own_session: (['dashboard'], []), refused_in_view: (['dashboard'], []), quiet: (['dashboard'], []),
        behind: (['dashboard'], [])})

def leave(tab):
    tab.evaluate("screen_('hidden')")
def back(tab):
    """From before the page hears of it, everything that can be read counts."""
    tab.evaluate("() => { window.seen = []; window.whole = true; screen_('visible') }")
def covered(tab, says=STATUS):
    """Neither the screen, a screen reader nor the keyboard has anything but the cover."""
    tab.wait_for_function("says => document.body.innerText.split(/\\s+/).join(' ').trim() === says", arg=says)
    assert tab.evaluate('window.seen') == [], tab.evaluate('window.seen')
    tree = tab.context.new_cdp_session(tab).send('Accessibility.getFullAXTree')['nodes']
    said = [str(n.get('name', {}).get('value', '')) for n in tree if not n['ignored'] and n['role']['value'] != 'RootWebArea']
    assert any('check who' in name.lower() or 'checking who' in name.lower() for name in said), said
    assert not any(word in name for name in said for word in ('Sam', 'sam@', 'Sign out', 'Search', 'Shared', 'Pause')), said
    assert tab.evaluate("""() => [[5, 5], [innerWidth / 2, innerHeight / 2], [innerWidth - 5, innerHeight - 5]]
        .every(at => document.elementFromPoint(...at).closest('.withheld'))""")
    for key in ('Escape', 'Escape', 'Control+k', 'm', 'PageDown', 'Tab', 'Tab'):
        tab.keyboard.press(key)
    tab.mouse.wheel(0, 300)
    assert tab.evaluate("document.querySelector('.withheld').open && !!document.activeElement.closest('.withheld, body')")
    assert tab.evaluate("document.activeElement === document.body || !!document.activeElement.closest('.withheld')")
def uncovered(tab, name):
    tab.locator('.withheld').wait_for(state='detached')
    tab.evaluate('window.whole = false')
    sams(tab, name)
def kims(tab, name):
    tab.locator('.withheld').wait_for(state='detached')
    account(tab, 'kim').wait_for(state='attached')
    assert not tab.locator('dialog[open], .player').count()
    if name != 'show':
        reveal(tab)
        tab.locator('.request-notices li').get_by_text('Kim Secret', exact=True).wait_for()
    assert tab.evaluate('window.seen') == [], tab.evaluate('window.seen')

def try_again(tab):
    """Unless something else on the page asked first and found out that it is Kim."""
    tab.evaluate("document.querySelector('.withheld button')?.click()")

def playing(tab, state):
    """A song of Sam's in the player at the bottom, with its title on the lock screen."""
    state.items['sam'].append(row(8, 'album', 'Sam Album', play=files('stream', 'Sam Song')))
    tab.goto(BASE + 'playing#/' + PAGES['dashboard'])
    reveal(tab)
    tab.locator('.request-notices .play-request').last.click()  # Also answers it.
    tab.wait_for_function("document.querySelector('.player audio')?.currentTime > 0")
    tab.evaluate("""() => { window.stops = 0
        document.querySelector('.player audio').addEventListener('pause', () => window.stops++) }""")
    settle(tab)
def sound(tab):
    return tab.evaluate("""async () => { const a = document.querySelector('.player audio'), at = a.currentTime
        await new Promise(done => setTimeout(done, 250))
        return [a.currentTime > at, window.stops, navigator.mediaSession.metadata?.title ?? null] }""")

def same(tab, state, name):
    """The usual case, with a slow and with a fast answer."""
    if name == 'dashboard':
        playing(tab, state)
    else:
        open_(tab, name)
    if name == 'My requests':
        tab.get_by_label('Filter titles').fill('Sam')
        settle(tab)
    focused = tab.locator({'dashboard': '.home-continue .resume-title', 'show': '.episode-list button.watched-toggle',
        'My requests': '.watchlist [type=search]'}[name]).last
    focused.focus()
    scrolled = """() => [scrollY, ...[...document.querySelectorAll('dialog:not(.withheld), .detail-strip ul')].map(e => [e.scrollTop, e.scrollLeft])]"""
    if name == 'dashboard':
        tab.evaluate('scrollTo(0, 100)')  # Not to the end, which moves when something there loads again.
    if name == 'show':
        tab.evaluate("document.querySelector('dialog[open]').scrollBy(0, 150)")
    settle(tab)
    before, at = boxes(tab), tab.evaluate(scrolled)
    assert name == 'My requests' or str(at).strip('[]0, ') , at
    for held in (True, False):
        leave(tab)
        calls = asked(state)
        state.hold = ['GET me'] if held else []
        if name == 'dashboard':
            assert sound(tab)[:2] == [True, 0], 'Plays on in the background'
        back(tab)
        if held:
            covered(tab)
            if name == 'dashboard':
                assert sound(tab) == [True, 0, 'Sam Song']
            release(tab, state)
        uncovered(tab, name)
        assert focused.evaluate(ACTIVE), tab.evaluate('document.activeElement.outerHTML.slice(0, 500)')
        assert tab.evaluate(scrolled) == at, (tab.evaluate(scrolled), at)
        unmoved(tab, before)
        assert asked(state) == calls + 1, state.log[-20:]
    if name == 'dashboard':
        assert sound(tab) == [True, 0, 'Sam Song']
    if name == 'My requests':
        assert focused.input_value() == 'Sam'

def someone_else(tab, state, name):
    if name == 'dashboard':
        playing(tab, state)
    else:
        open_(tab, name)
    leave(tab)
    signed_in(state, 'kim')
    tab.evaluate('window.late = 600')
    back(tab)
    covered(tab)
    kims(tab, name)

def no_answer(tab, state, name):
    """Said, silent, and tried again from the keyboard. First it was still Sam, then it is Kim."""
    if name == 'dashboard':
        playing(tab, state)
    else:
        open_(tab, name)
    focused = tab.locator('.episode-list button' if name == 'show' else '.home-continue .resume-title').last
    focused.focus()
    leave(tab)
    state.lost = ('me',)
    back(tab)
    retry = tab.locator('.withheld').get_by_role('button', name='Retry')
    retry.wait_for()
    assert retry.evaluate(ACTIVE) and tab.locator('.withheld [role=alert]').count() == 1
    covered(tab, FAILED)
    assert retry.bounding_box()['height'] >= 44
    if name == 'dashboard':
        assert sound(tab) == [False, 1, None]
        # Looking away does not start it again, and a media key does not either.
        leave(tab)
        assert not sound(tab)[0]
        back(tab)
        retry.wait_for()
        tab.evaluate("document.querySelector('.player audio').play().catch(() => {})")
        assert not sound(tab)[0]
    retry.focus()
    state.lost, state.hold = (), ['GET me']
    calls = asked(state)
    tab.keyboard.press('Enter')
    tab.get_by_text('Trying again').wait_for()
    tab.keyboard.press('Enter')
    settle(tab)
    assert asked(state) == calls + 1, 'Asked twice at once'
    assert retry.evaluate(ACTIVE) and retry.get_attribute('aria-disabled') == 'true'
    release(tab, state)
    uncovered(tab, name)
    assert focused.evaluate(ACTIVE)
    if name == 'dashboard':
        assert sound(tab)[::2] == [True, 'Sam Song']
    leave(tab)
    state.lost = ('me',)
    back(tab)
    retry.wait_for()
    state.lost = ()
    signed_in(state, 'kim')
    try_again(tab)
    kims(tab, name)

def no_connection(tab, state, name):
    """Goes on by itself."""
    open_(tab, name)
    leave(tab)
    offline = lambda route: route.abort('connectionfailed')
    tab.context.route('**/api/v1/**', offline)
    back(tab)
    covered(tab, FAILED)
    tab.context.unroute('**/api/v1/**', offline)
    tab.evaluate("dispatchEvent(new Event('offline')); dispatchEvent(new Event('online'))")
    uncovered(tab, name)

def too_late(tab, state, name):
    """No answer at all ends in the same message. What is answered for an earlier look does not count."""
    open_(tab, name)
    leave(tab)
    state.hold = ['GET me']
    back(tab)
    covered(tab)
    leave(tab)
    tab.clock.install()
    state.hold = ['GET me']
    back(tab)
    settle(tab)
    first = state.held.pop(0)
    try:
        state.answer(first[1], 'sam')
    except Exception as error:
        assert 'handled' not in str(error), error  # The page gave up on it.
    covered(tab)
    tab.clock.run_for(10500)
    covered(tab, FAILED)
    signed_in(state, 'kim')
    try_again(tab)
    kims(tab, name)

def own_session(tab, state, name):
    """Sam signed in again elsewhere. That is refused once, and goes on without an error."""
    playing(tab, state)
    leave(tab)
    signed_in(state, 'sam')
    calls = len(state.log)
    back(tab)
    uncovered(tab, name)
    settle(tab)
    settle(tab)
    assert 'error' not in tab.evaluate('window.seen')
    assert sound(tab)[::2] == [True, 'Sam Song']
    assert any(entry[-1] == 412 for entry in state.log[calls:]), 'The control: the session was refused'
    assert len(state.log) - calls < 40, state.log[calls:]

def refused_in_view(tab, state, name):
    """Two windows side by side: nobody comes back, but the next request is refused."""
    playing(tab, state)
    signed_in(state, 'kim')
    state.hold = ['GET me']
    tab.evaluate("""() => { new MutationObserver(() => {
        if (!window.whole && 'withheld' in document.documentElement.dataset) { window.seen = []; window.whole = true }
        }).observe(document.documentElement, {attributes: true})
        dispatchEvent(new Event('online')) }""")
    covered(tab)
    assert not sound(tab)[0]
    release(tab, state)
    kims(tab, name)

def quiet(tab, state, name):
    """One question for each return, and none by itself or for a filter."""
    open_(tab, name)
    tab.clock.install()
    leave(tab)
    calls = asked(state)
    for _ in range(3):
        tab.clock.fast_forward(60000)
        settle(tab)
    assert asked(state) == calls, 'Asked while nobody is looking'
    back(tab)
    uncovered(tab, name)
    tab.evaluate("location.hash += '?view=other'")
    for _ in range(3):
        tab.clock.fast_forward(60000)
        settle(tab)
    assert asked(state) == calls + 1, asked(state) - calls

def behind(tab, state, name):
    """Opened in the background as Sam. By the first time anyone looks, it is Kim's browser."""
    tab.evaluate("window.name = 'behind'")
    tab.goto(BASE + 'behind#/' + PAGES[name])
    tab.locator('.home-continue').first.wait_for(state='attached')
    settle(tab)
    signed_in(state, 'kim')
    tab.evaluate('window.late = 600')
    back(tab)
    covered(tab)
    kims(tab, name)
