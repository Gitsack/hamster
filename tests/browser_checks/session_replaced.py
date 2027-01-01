"""The server says that the cookie is another session's. Until it says whose, the page shows nothing."""
from browser_checks.account_switch import BROWSER, REASON, Shared, look, settle, switch, uid, visit
from browser_checks.request_notices import reveal

# A sleeping tab does not hear from the others, and only learns of it from the server.
ASLEEP = """addEventListener('storage', e => e.stopImmediatePropagation())"""
# Playing without a file or a sound device. It stands for the player, whose title is on the lock screen.
PLAY = """async () => {
    const canvas = document.createElement('canvas'), video = document.createElement('video')
    canvas.getContext('2d').fillRect(0, 0, 9, 9)
    Object.assign(video, {id: 'film', muted: true, srcObject: canvas.captureStream(10)})
    document.body.append(video)
    navigator.mediaSession.metadata = new MediaMetadata({title: 'For sam'})
    await video.play() }"""
# Someone looks at another tab and comes back.
AWAY = """() => { for (const state of ['hidden', 'visible']) {
    Object.defineProperty(document, 'hidden', {configurable: true, get: () => state === 'hidden'})
    Object.defineProperty(document, 'visibilityState', {configurable: true, get: () => state})
    document.dispatchEvent(new Event('visibilitychange', {bubbles: true})) } }"""
MEDIA = "() => [document.querySelector('#film').paused, navigator.mediaSession.metadata?.title]"

def check_session_replaced(page):
    page.goto('about:blank')  # This tab would go on asking for the real account.
    page.context.add_init_script(BROWSER)
    for run in (failed, someone_else, nobody, no_answer, same_person, connection):
        for width in (1280, 390):
            state = Shared()
            page.context.route('**/api/v1/**', state.handle)
            tab, other = page.context.new_page(), page.context.new_page()
            tab.add_init_script(ASLEEP)
            tab.set_viewport_size(dict(width=width, height=787))
            broken = []
            for each in (tab, other):
                each.on('pageerror', lambda e: broken.append(str(e)))
            try:
                run(tab, other, state, f'{run.__name__}-{width}')
                assert not broken, broken
            except Exception as error:
                raise AssertionError(f'{run.__name__} {width}') from error
            finally:
                tab.evaluate("['fake-subscription', 'shown', 'hamster.session'].forEach(k => localStorage.removeItem(k))")
                tab.close()
                other.close()
                page.context.unroute('**/api/v1/**', state.handle)

def notices(tab, name):
    visit(tab, name, 'tools/overview')
    reveal(tab)
    tab.get_by_text(REASON).wait_for()

def details(tab, state, name):
    state.items['sam'].pop()
    visit(tab, name, 'movies/' + uid(102))
    tab.locator('dialog h3').get_by_text('For sam', exact=True).wait_for()

def withheld(tab):
    """Neither the screen nor a screen reader has anything but the cover."""
    tab.locator('.withheld[open]').wait_for()
    assert tab.locator('body').inner_text().split() == 'Hamster Checking who is signed in…'.split()
    tree = tab.context.new_cdp_session(tab).send('Accessibility.getFullAXTree')['nodes']
    said = [str(n.get('name', {}).get('value', '')) for n in tree if not n['ignored']]
    assert any('Checking who' in name for name in said), said
    assert not any(word in name for name in said for word in ('Sam', 'sam', 'Sign out', 'Mark all', 'Search')), said
    assert tab.evaluate("""() => [...document.querySelectorAll('body *')].every(e =>
        e.closest('.withheld') || getComputedStyle(e).visibility === 'hidden')""")
    assert tab.evaluate("""() => [[5, 5], [innerWidth / 2, innerHeight / 2], [innerWidth - 5, innerHeight - 5]]
        .every(at => document.elementFromPoint(...at).closest('.withheld'))""")
    # Keys reach neither the page nor the cover.
    for key in ('Escape', 'Escape', 'Control+k', 'Tab', 'Enter'):
        tab.keyboard.press(key)
    assert tab.locator('.withheld[open]').is_visible()

def refused(tab, says):
    tab.locator('.load-failure').get_by_text(says).wait_for()
    text = tab.locator('body').inner_text()
    assert 'Couldn’t open Hamster' in text and 'Sam' not in text and 'sam' not in text, text
    assert 'sam' not in tab.content().lower() and not tab.locator('[name=email], .withheld').count()

def failed(tab, other, state, name):
    """Someone else signed in. The check takes long, then fails. That is no sign-in form."""
    notices(tab, name)
    switch(other, 'kim', name + '-other')
    state.hold = ['GET me']
    tab.get_by_role('button', name='Mark all read').click()
    withheld(tab)
    assert state.release(503) == 1
    refused(tab, 'error 503')
    tab.locator('.load-failure').get_by_role('button').click()
    reveal(tab)
    tab.get_by_text('Kim Secret').first.wait_for()
    assert 'Sam' not in tab.locator('body').inner_text() and not state.reads

def someone_else(tab, other, state, name):
    """Open details of the first person are covered, then gone."""
    details(tab, state, name)
    tab.evaluate(PLAY)
    switch(other, 'kim', name + '-other')
    state.hold = ['GET me']
    look(tab)
    withheld(tab)
    assert tab.evaluate(MEDIA) == [True, None]
    assert state.release() == 1
    tab.locator('.movie').get_by_text('For kim').first.wait_for()
    assert not tab.locator('dialog[open]').count() and 'For sam' not in tab.content()
    assert not state.reads, state.reads

def nobody(tab, other, state, name):
    """The new session ended as well before the check was answered."""
    details(tab, state, name)
    switch(other, 'kim', name + '-other')
    state.hold = ['GET me']
    look(tab)
    withheld(tab)
    assert state.release(401) == 1
    tab.locator('[name=email]').wait_for()
    assert 'sam' not in tab.content().lower() and not tab.locator('dialog[open]').count()

def no_answer(tab, other, state, name):
    """The cover does not stay forever."""
    tab.clock.install()
    details(tab, state, name)
    switch(other, 'kim', name + '-other')
    state.hold = ['GET me']
    look(tab)
    withheld(tab)
    tab.clock.fast_forward(9000)
    withheld(tab)
    tab.clock.fast_forward(1500)
    refused(tab, 'taking too long')
    state.release()

def same_person(tab, other, state, name):
    """The same person got a new session, as after enrolling a browser. They continue where they were."""
    details(tab, state, name)
    button = tab.locator('dialog[open] button:not([disabled])').last
    button.focus()
    tab.evaluate("document.activeElement.dataset.mark = 'same'")
    tab.evaluate(PLAY)
    scrolled = tab.evaluate("""() => { const all = [...document.querySelectorAll('dialog[open], dialog[open] *')]
        const box = all.find(e => e.scrollHeight > e.clientHeight + 20 && /auto|scroll/.test(getComputedStyle(e).overflowY))
        if (box) { box.scrollTop = 15; window.box = box }
        return box?.scrollTop }""")
    state.logins += 1
    state.hold = ['GET me']
    look(tab)
    withheld(tab)
    assert tab.evaluate(MEDIA) == [True, None]
    assert state.release() == 1
    tab.locator('.withheld').wait_for(state='detached')
    tab.locator('dialog h3').get_by_text('For sam', exact=True).wait_for()
    assert tab.evaluate('document.activeElement.dataset.mark') == 'same'
    assert tab.evaluate('window.box?.scrollTop ?? null') == scrolled
    tab.wait_for_function("!document.querySelector('#film').paused")
    assert tab.evaluate(MEDIA) == [False, 'For sam']
    # The page works in the new session, and its keys are back.
    tab.keyboard.press('Escape')
    tab.locator('dialog[open]').wait_for(state='detached')
    notices(tab, name + '-act')
    state.logins += 1
    look(tab)
    settle(tab)
    tab.get_by_role('button', name='Mark Sam Secret as read').click()
    tab.get_by_text(REASON).wait_for(state='detached')
    assert len(state.reads) == 1, state.reads

def connection(tab, other, state, name):
    """No answer, or a failing one, says nothing about the session. The page stays, but nobody sees it."""
    notices(tab, name)
    offline = lambda route: route.abort('connectionfailed')
    reason = tab.get_by_text(REASON)
    for how in ('slow', 503, 500, 'offline'):
        if how == 'offline':
            tab.context.route('**/api/v1/**', offline)
        else:
            state.hold = ['GET me']
        tab.evaluate(AWAY)
        if how != 'offline':
            withheld(tab)
        if how == 'offline':
            tab.locator('.withheld').get_by_role('alert').wait_for()
            tab.context.unroute('**/api/v1/**', offline)
        else:
            assert state.release(None if how == 'slow' else how) == 1, how
        if how != 'slow':
            tab.locator('.withheld').get_by_role('button', name='Retry').click()
        tab.locator('.withheld').wait_for(state='detached')
        assert reason.is_visible(), how
    assert not tab.locator('.load-failure').count()
