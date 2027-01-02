"""A push for one account reaches the browser after a sign-out or for the next account.

The message goes to the real service worker through DevTools, so no push service is involved.
Headless Chromium refuses to show notifications: a cache stands in for the screen."""
import json

from browser_checks.account_switch import (BROWSER, Shared, account, look, only, settle, sign_in, sign_out, turn_on,
    visit)
from browser_checks.request_notices import uid

ORIGIN = 'http://127.0.0.1:43337'
TITLE = 'Sam Secret is ready to watch.'
SCREEN = """
    ServiceWorkerRegistration.prototype.getNotifications = async () => {
        const screen = await caches.open('screen')
        return Promise.all((await screen.keys()).map(async key => ({...await (await screen.match(key)).json(),
            close: () => screen.delete(key)})))
    }
"""
WORKER = SCREEN + """
    ServiceWorkerRegistration.prototype.showNotification = async (title, options) => {
        const screen = await caches.open('screen')
        await screen.put('/' + options.tag, new Response(JSON.stringify({title, ...options})))
    }
    // Only a real click may bring a window to the front.
    WindowClient.prototype.focus = async function () { return this }
    Clients.prototype.openWindow = async url => { self.opened = url }
"""
CLICK = """async () => {
    const [shown] = await registration.getNotifications()
    const event = new Event('notificationclick')
    let done
    Object.defineProperties(event, {notification: {value: shown}, waitUntil: {value: work => { done = work }}})
    dispatchEvent(event)
    await done
}"""

def check_late_push(page):
    page.goto('about:blank')
    page.context.add_init_script(BROWSER + ';if (window.ServiceWorkerRegistration) {' + SCREEN + '}')
    for run in (same_account, same_account_returns, after_sign_out, after_switch, before_the_server_knows,
                shown_then_switched, clicked_then_switched, clicked_after_switch, *REPLACED):
        state = Shared()
        # Only the title both of them asked for.
        for items in (state.items['sam'], state.items['kim']):
            del items[0]
        page.context.route('**/api/v1/**', state.handle)
        tab = page.context.new_page()
        tab.set_default_timeout(12000)
        broken = []
        tab.on('pageerror', lambda e: broken.append(str(e)))
        try:
            turn_on(tab, 'late-' + run.__name__)
            run(tab, state)
            assert not broken, broken
        except Exception as error:
            raise AssertionError(run.__name__) from error
        finally:
            tab.evaluate("""async () => {
                localStorage.removeItem('fake-subscription'); localStorage.removeItem('hamster.session')
                for (const name of await caches.keys()) await caches.delete(name)
                for (const worker of await navigator.serviceWorker.getRegistrations()) await worker.unregister()
            }""")
            tab.close()
            page.context.unroute('**/api/v1/**', state.handle)

def worker(tab):
    tab.evaluate('navigator.serviceWorker.ready.then(() => 1)')
    return tab.context.service_workers[-1]
def deliver(tab, state):
    """What the server sent Sam while titles were on."""
    worker(tab).evaluate('() => {' + WORKER + '}')
    devtools = tab.context.new_cdp_session(tab)
    found = []
    devtools.on('ServiceWorker.workerRegistrationUpdated', lambda e: found.extend(e['registrations']))
    devtools.send('ServiceWorker.enable')
    while not found:
        tab.wait_for_timeout(50)
    message = dict(body=TITLE, tag='late', url='/#/movies/' + uid(102), user=state.users['sam']['id'])
    devtools.send('ServiceWorker.deliverPushMessage', dict(origin=ORIGIN,
        registrationId=[r for r in found if not r['isDeleted']][-1]['registrationId'], data=json.dumps(message)))
    settle(tab)
    devtools.detach()
def screen(tab):
    return tab.evaluate('navigator.serviceWorker.ready.then(r => r.getNotifications())'
                        '.then(all => all.map(({close, ...shown}) => shown))')
def neutral(tab):
    """Something has to be shown for every push, but nothing of Sam's."""
    shown = screen(tab)
    assert len(shown) == 1 and 'Sam' not in json.dumps(shown) and uid(102) not in json.dumps(shown), shown
def click(tab):
    worker(tab).evaluate(CLICK)
    settle(tab)
def opened(tab, user):
    tab.locator('dialog h3').get_by_text('For ' + user, exact=True).wait_for()
def untouched(tab, state):
    """Kim sees no title Sam was told about, and their own notice for it is still new."""
    only(tab, 'kim')
    settle(tab)
    assert not tab.locator('dialog[open]').count(), tab.url
    assert not state.reads and len(state.items['kim']) == 1, state.reads
def ended(tab, state):
    """The session ends without a sign-out, as it does after some hours."""
    state.user = None
    look(tab)
    tab.locator('[name=email]').wait_for()

def same_account(tab, state):
    deliver(tab, state)
    assert [s['body'] for s in screen(tab)] == [TITLE], screen(tab)
    click(tab)
    opened(tab, 'sam')
    tab.wait_for_timeout(200)
    assert state.reads == [[uid(2)]], state.reads

def same_account_returns(tab, state):
    """Without a sign-out messages go on. The title opens once Sam is back."""
    ended(tab, state)
    deliver(tab, state)
    assert [s['body'] for s in screen(tab)] == [TITLE], screen(tab)
    click(tab)
    sign_in(tab, 'sam')
    opened(tab, 'sam')

def after_sign_out(tab, state):
    with tab.expect_navigation(url=ORIGIN + '/'):
        sign_out(tab)
    tab.locator('[name=email]').wait_for()
    deliver(tab, state)
    neutral(tab)
    click(tab)
    sign_in(tab, 'kim')
    untouched(tab, state)

def after_switch(tab, state):
    ended(tab, state)
    sign_in(tab, 'kim')
    settle(tab)
    deliver(tab, state)
    neutral(tab)
    click(tab)
    untouched(tab, state)

def before_the_server_knows(tab, state):
    """Kim is signed in, but the answer that ends Sam's subscription is still missing."""
    ended(tab, state)
    state.hold = ['POST me/push/check']
    sign_in(tab, 'kim')
    settle(tab)
    deliver(tab, state)
    neutral(tab)
    click(tab)
    untouched(tab, state)

def shown_then_switched(tab, state):
    """A message that was on the screen already goes away, also when the server does not answer."""
    ended(tab, state)
    deliver(tab, state)
    assert len(screen(tab)) == 1
    state.hold = ['POST me/push/check']
    sign_in(tab, 'kim')
    settle(tab)
    assert screen(tab) == [], screen(tab)

def clicked_then_switched(tab, state):
    """The click leads to the sign-in form, and Kim is the one who signs in."""
    ended(tab, state)
    deliver(tab, state)
    click(tab)
    tab.reload()
    sign_in(tab, 'kim')
    untouched(tab, state)

def clicked_after_switch(tab, state):
    """The click arrives in the page of the next account."""
    deliver(tab, state)
    shown = screen(tab)
    state.user = 'kim'
    look(tab)
    account(tab, 'kim').wait_for()
    assert shown[0]['data']['url'].endswith('?for=' + state.users['sam']['id'])
    tab.evaluate("url => { location.hash = url.split('#')[1] }", shown[0]['data']['url'])
    untouched(tab, state)

# The server refuses Sam's session because the cookie is another one's, but the question who it
# is now gets no answer, or a failed one. Until then nobody knows who holds the device.

def replaced(tab, state, by='kim', fails=False):
    state.user = by
    state.logins += 1
    state.hold = ['GET me']
    before = len(state.log)
    look(tab)
    while not state.held:
        tab.wait_for_timeout(20)
    assert any(entry[2:] == (412,) for entry in state.log[before:]), state.log[before:]
    if fails:
        assert state.release(503) == 1
        # The sign-in form, or a failure with Retry.
        tab.locator('.desktop-sidebar').wait_for(state='detached')
    settle(tab)
def tapped(tab, shown):
    """A tap that was already on its way when the message was taken off the screen."""
    worker(tab).evaluate(CLICK.replace('const [shown] = await registration.getNotifications()',
        'const shown = {data: ' + json.dumps(shown['data']) + ', close() {}}'))
    settle(tab)

def replaced_hides_shown(tab, state, fails=False):
    deliver(tab, state)
    assert [s['body'] for s in screen(tab)] == [TITLE], screen(tab)
    replaced(tab, state, fails=fails)
    assert screen(tab) == [], screen(tab)
def replaced_hides_shown_failed(tab, state):
    replaced_hides_shown(tab, state, True)

def replaced_late_message(tab, state, fails=False):
    replaced(tab, state, fails=fails)
    deliver(tab, state)
    neutral(tab)
    click(tab)
    assert uid(102) not in tab.url and not tab.locator('dialog[open]').count(), tab.url
    if fails:
        tab.reload()
    untouched(tab, state)
def replaced_late_message_failed(tab, state):
    replaced_late_message(tab, state, True)

def replaced_late_tap(tab, state, fails=False):
    deliver(tab, state)
    shown = screen(tab)[0]
    replaced(tab, state, fails=fails)
    state.hold = ['GET me']
    tapped(tab, shown)
    assert uid(102) not in tab.url and not tab.locator('dialog[open]').count(), tab.url
    state.hold = []
    state.release()
    untouched(tab, state)
def replaced_late_tap_failed(tab, state):
    replaced_late_tap(tab, state, True)

def replaced_same_account(tab, state):
    """Sam signed in again elsewhere. Once that is known, everything is as before."""
    replaced(tab, state, by='sam')
    deliver(tab, state)
    neutral(tab)
    assert state.release() == 1
    settle(tab)
    neutral(tab)  # It says that there is news, so it stays.
    works_for_sam(tab, state)
def works_for_sam(tab, state):
    deliver(tab, state)
    assert [s['body'] for s in screen(tab)] == [TITLE], screen(tab)
    click(tab)
    opened(tab, 'sam')

def replaced_failed_then_back(tab, state):
    replaced(tab, state, by='sam', fails=True)
    deliver(tab, state)
    neutral(tab)
    tab.reload()
    account(tab, 'sam').wait_for()
    settle(tab)
    works_for_sam(tab, state)

def replaced_other_tab_knows(tab, state):
    """The tab where Sam signed in again is sure, so a forgotten one takes nothing away for good."""
    other = tab.context.new_page()
    try:
        visit(tab, 'forgotten', 'tools/overview')
        account(tab, 'sam').wait_for()
        settle(tab)
        state.logins += 1
        visit(other, 'sure', 'tools/overview')
        account(other, 'sam').wait_for()
        settle(other)
        # Its session name is still the old one.
        replaced_in(tab, state)
        deliver(other, state)
        assert [s['body'] for s in screen(other)] == [TITLE], screen(other)
    finally:
        other.close()
def replaced_in(tab, state):
    state.hold = ['GET me']
    look(tab)
    while not state.held:
        tab.wait_for_timeout(20)
    settle(tab)

def replaced_answer_too_late(tab, state):
    """The answer says Sam, but Kim has signed in since. It gives Sam nothing back."""
    other = tab.context.new_page()
    try:
        replaced(tab, state, by='sam')
        state.user = 'kim'
        state.logins += 1
        old = dict(state.users['sam'], session=f'sam-{state.logins - 1}')
        visit(other, 'next', 'tools/overview')
        account(other, 'kim').wait_for()
        settle(other)
        state.hold = ['POST me/push/check', 'GET me', 'GET me']  # And nothing else answers.
        for _, route in state.held:
            route.fulfill(json=old)
        state.held = []
        settle(tab)
        deliver(other, state)
        neutral(other)
    finally:
        other.close()

def offline_changes_nothing(tab, state):
    """Failures without a refusal say nothing about the account."""
    for status in (503, None):
        state.hold = ['GET me/notices']
        look(tab)
        while not state.held:
            tab.wait_for_timeout(20)
        if status:
            state.release(status)
        else:
            for _, route in state.held:
                route.abort('internetdisconnected')
            state.held = []
        settle(tab)
        deliver(tab, state)
        assert [s['body'] for s in screen(tab)] == [TITLE], screen(tab)
    click(tab)
    opened(tab, 'sam')

REPLACED = (replaced_hides_shown, replaced_hides_shown_failed, replaced_late_message, replaced_late_message_failed,
    replaced_late_tap, replaced_late_tap_failed, replaced_same_account, replaced_failed_then_back,
    replaced_other_tab_knows, replaced_answer_too_late, offline_changes_nothing)
