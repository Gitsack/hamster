"""Two accounts share one browser. A tab that was left open for the first one never acts as the next."""
from urllib.parse import urlsplit

from browser_checks.request_notices import SUBSCRIBE, Server, reveal, row, uid

BASE = 'http://127.0.0.1:43337/?qa=switch-'
REASON = 'Sam only: wrong language.'
SHOW = "localStorage.setItem('shown', JSON.stringify(['Sam Second is ready.']))"

# Headless Chromium has no push service and shows no notifications. Both are shared between
# tabs here, as the real ones are. A permission question stays open until it is answered.
BROWSER = 'if (window.ServiceWorkerRegistration && window.PushManager) {' + SUBSCRIBE + """;(() => {
    Object.defineProperty(Notification, 'permission', {get: () => 'granted'})
    Notification.requestPermission = () => window.ask
        ? new Promise(done => window.answer = () => done('granted')) : Promise.resolve('granted')
    ServiceWorkerRegistration.prototype.getNotifications = async () =>
        JSON.parse(localStorage.getItem('shown') || '[]').map(body => ({body,
            close: () => localStorage.removeItem('shown')}))
})()}"""

class Shared(Server):
    """One cookie for every tab. An answer can be held back and belongs to whoever asked."""
    def __init__(self):
        super().__init__()
        self.key = 'BA'
        self.items = dict(ada=[],
            sam=[row(1, 'movie', 'Sam Secret', 'declined', reason=REASON, item=False), row(2, 'movie', 'Sam Second')],
            kim=[row(6, 'movie', 'Kim Secret', 'declined', reason='Kim only: too long.', item=False),
                 row(2, 'movie', 'Kim Second')])
        # Both asked for the same title, but each has a request of their own.
        self.items['kim'][1].update(id=uid(7), requests=[dict(id=uid(7), askedAt='7', marks=dict(ready=1))])
        self.asked = {user: list(items) for user, items in self.items.items()}
        self.log, self.held, self.hold = [], [], []
        self.logins = 0

    def me(self, user):
        return dict(self.users[user], session=f'{user}-{self.logins}')

    def handle(self, route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        key = route.request.method + ' ' + path
        named = route.request.headers.get('x-hamster-session')
        if self.user and named and named != self.me(self.user)['session']:
            self.log.append((self.user, key, 412))
            return route.fulfill(status=412, body='')
        self.log.append((self.user, key))
        if key in self.hold:
            self.hold.remove(key)
            return self.held.append((self.user, route))
        self.answer(route, self.user)

    def release(self, status=None):
        """Answers held requests as the account that sent them. The browser may have cancelled some."""
        held, self.held = self.held, []
        for user, route in held:
            try:
                route.fulfill(status=status, body='') if status else self.answer(route, user)
            except Exception as error:
                assert 'handled' not in str(error), error
        return len(held)

    def answer(self, route, user):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path == 'login':
            self.user = route.request.post_data_json['email'].split('@')[0]
            self.logins += 1
            return route.fulfill(json=dict(user=self.me(self.user)))
        if path == 'logout':
            # As on the server: without a name, the answer clears whatever cookie is there by then.
            if self.user == user or not route.request.headers.get('x-hamster-session'):
                self.user = None
            return route.fulfill(status=204)
        if not user:
            return route.fulfill(status=401, body='')
        if path == 'me':
            return route.fulfill(json=self.me(user))
        if path in ('movies', 'movies/' + uid(102)):
            film = dict(id=uid(102), title='For ' + user, year=2024, genres=[], hasFile=True)
            return route.fulfill(json=film if '/' in path else [film])
        if path == 'user/profile':
            return route.fulfill(json=dict(librarySorts={}))
        if path in ('queue', 'user/resume', 'user/next'):
            return route.fulfill(json=[])
        # Sending yields to other requests, so work out the whole answer before that.
        reply = Reply(route.request)
        now, self.user = self.user, user
        device = self.device
        super().handle(reply)
        self.user = now
        if device and device[0] != user and path == 'me/push' and route.request.method == 'DELETE':
            self.device = device  # The server only removes a browser for its own account.
        # Nothing may reach the real session behind these made-up accounts.
        route.fulfill(**reply.answer) if reply.answer else route.abort()

class Reply:
    def __init__(self, request):
        self.request, self.answer = request, None
    def fulfill(self, **answer):
        self.answer = answer
    def fallback(self):
        pass

def check_account_switch(page):
    page.goto('about:blank')  # This tab would go on asking for the real account.
    page.context.add_init_script(BROWSER)
    for run in (late_read, late_notices, late_retry, open_title, open_title_expired, sign_out_overtaken, sign_out_answered_late,
                idle_tab, push_question, push_question_kept, push_register_late, push_check, shown_messages, expired):
        state = Shared()
        page.context.route('**/api/v1/**', state.handle)
        # The refusals are expected here, so these tabs only report errors of the page itself.
        broken = []
        tabs = [page.context.new_page(), page.context.new_page()]
        for tab in tabs:
            tab.set_default_timeout(12000)
            tab.on('pageerror', lambda e: broken.append(str(e)))
        try:
            run(*tabs, state)
            assert not broken, broken
        except Exception as error:
            raise AssertionError(run.__name__) from error
        finally:
            tabs[0].evaluate("['fake-subscription', 'shown', 'hamster.session'].forEach(k => localStorage.removeItem(k))")
            for tab in tabs:
                tab.close()
            page.context.unroute('**/api/v1/**', state.handle)

def visit(tab, name, route):
    tab.goto(BASE + name + '#/' + route)
def rows(tab):
    return tab.locator('.request-notices li strong').all_text_contents()
def settle(tab):
    tab.wait_for_timeout(300)
def look(tab):
    """Coming back to a tab asks for notices again."""
    tab.evaluate("document.dispatchEvent(new Event('visibilitychange', {bubbles: true}))")
def account(tab, user):
    return tab.locator('.desktop-sidebar .account-trigger').filter(has_text=user.title())
def only(tab, user):
    """Everything on this page belongs to one account."""
    account(tab, user).wait_for()
    text = tab.locator('body').inner_text()
    for name in {'sam', 'kim', 'ada'} - {user}:
        for private in (name.title() + ' Secret', name.title() + ' Second', name.title() + ' only', 'For ' + name):
            assert private not in text, (user, private)
def sign_in(tab, user):
    tab.locator('[name=email]').fill(user + '@example.test')
    tab.locator('[name=password]').fill('secret')
    tab.locator('form .primary').click()
    account(tab, user).wait_for()
def sign_out(tab):
    tab.locator('.desktop-sidebar').get_by_role('button', name='Sign out').click()
def switch(tab, user, name):
    """The other tab changes the account the way people do."""
    visit(tab, name, 'tools/account')
    with tab.expect_navigation(url='http://127.0.0.1:43337/'):
        sign_out(tab)
    sign_in(tab, user)
def turn_on(tab, name='push'):
    visit(tab, name, 'tools/account')
    tab.get_by_role('button', name='Turn on for this device').click()
    tab.get_by_label('Show titles').wait_for()
def subscription(tab):
    return tab.evaluate("localStorage.getItem('fake-subscription')")
def kept(state, tab, before):
    """Kim is still signed in with the same subscription, here and on the server."""
    settle(tab)
    assert state.user == 'kim', 'The next account was signed out'
    assert (subscription(tab), state.device) == before, (before, subscription(tab), state.device)

def late_read(page, other, state):
    """Marking everything read is still on its way when the account changes."""
    visit(page, 'read', 'tools/overview')
    reveal(page)
    page.get_by_text(REASON).wait_for()
    state.hold = ['POST me/notices/read']
    page.get_by_role('button', name='Mark all read').click()
    page.wait_for_timeout(100)
    switch(other, 'kim', 'read-other')
    look(page)
    account(page, 'kim').wait_for()
    reveal(page)
    page.get_by_text('Kim Secret').wait_for()
    assert state.release() == 1
    settle(page)
    only(page, 'kim')
    assert rows(page) == ['Kim Secret', 'Kim Second'], rows(page)
    assert state.items['sam'] == [] and state.reads == [[uid(1), uid(2)]], state.reads
    # And the new account's own action is theirs.
    page.get_by_role('button', name='Mark Kim Secret as read').click()
    page.get_by_text('Kim Secret').wait_for(state='detached')
    assert ('kim', 'POST me/notices/read') in state.log and state.reads[-1] == [uid(6)]

def late_notices(page, other, state):
    """A list with a private title and reason arrives after the switch."""
    state.hold = ['GET me/notices']
    visit(page, 'list', 'requests')
    page.get_by_role('heading', name='My requests').first.wait_for()
    page.wait_for_timeout(100)
    switch(other, 'kim', 'list-other')
    state.release()
    settle(page)
    look(page)
    account(page, 'kim').wait_for()
    reveal(page)
    settle(page)
    only(page, 'kim')
    assert rows(page) == ['Kim Secret', 'Kim Second'], rows(page)

def late_retry(page, other, state):
    """The same after a failure: the first person's second try is still running at the switch."""
    state.hold = ['GET me/notices']
    visit(page, 'retry', 'tools/overview')
    page.get_by_text('Checking for new answers').wait_for()
    assert state.release(500) == 1
    state.hold = ['GET me/notices']
    retry = page.locator('.request-notices').get_by_role('button', name='Retry')
    retry.click()
    page.get_by_text('Trying again').wait_for()
    switch(other, 'kim', 'retry-other')
    look(page)
    account(page, 'kim').wait_for()
    reveal(page)
    assert state.release() == 1
    settle(page)
    only(page, 'kim')
    assert rows(page) == ['Kim Secret', 'Kim Second'], rows(page)
    assert not retry.count()

def open_title(page, other, state):
    """A title the first person left open is not read by the second one in the background."""
    state.items['sam'].pop()
    visit(page, 'open', 'movies/' + uid(102))
    page.locator('dialog h3').get_by_text('For sam', exact=True).wait_for()
    switch(other, 'kim', 'open-other')
    look(page)
    only(page, 'kim')
    page.locator('.movie').first.wait_for()
    settle(page)
    assert not page.locator('dialog[open]').count() and page.url.endswith('#/movies'), page.url
    assert not state.reads and len(state.items['kim']) == 2, state.reads
    # Opening it is still an answer for the person who does.
    page.locator('.movie').first.click()
    page.locator('dialog h3').get_by_text('For kim', exact=True).wait_for()
    settle(page)
    assert state.reads == [[uid(7)]], state.reads

def open_title_expired(page, other, state):
    """The same in one tab. The person who comes back finds the title still open."""
    state.items['sam'].pop()
    for user, title in (('sam', True), ('kim', False)):
        state.user = 'sam'
        visit(page, 'left-' + user, 'movies/' + uid(102))
        page.locator('dialog h3').get_by_text('For sam', exact=True).wait_for()
        state.user = None
        look(page)
        page.locator('[name=email]').wait_for()
        sign_in(page, user)
        settle(page)
        assert bool(page.locator('dialog h3').count()) == title, user
    assert not state.reads, state.reads

def sign_out_overtaken(page, other, state):
    """Signing out waits for push. Meanwhile someone else signs in and turns push on."""
    turn_on(page)
    state.hold = ['DELETE me/push']
    sign_out(page)
    page.wait_for_timeout(100)
    switch(other, 'kim', 'out-other')
    turn_on(other)
    before = subscription(other), state.device
    assert before[1][0] == 'kim' and state.release() == 1
    kept(state, other, before)
    only(page, 'kim')

def sign_out_answered_late(page, other, state):
    """The server signed the first one out, but its answer arrives after the next sign-in."""
    visit(page, 'late-out', 'tools/account')
    account(page, 'sam').wait_for()
    visit(other, 'late-out-other', 'tools/account')
    account(other, 'sam').wait_for()
    state.hold = ['POST logout']
    sign_out(page)
    page.wait_for_timeout(100)
    state.user = None
    look(other)
    other.locator('[name=email]').wait_for()
    sign_in(other, 'kim')
    turn_on(other)
    before = subscription(other), state.device
    assert state.release() == 1
    kept(state, other, before)
    other.reload()
    only(other, 'kim')

def idle_tab(page, other, state):
    """Someone presses a button in a tab that still shows the first account."""
    # A sleeping tab does not hear from the others.
    page.add_init_script("addEventListener('storage', e => e.stopImmediatePropagation())")
    for name in ('Turn off', 'Show titles', 'Send a test', 'Sign out'):
        state.user = 'sam'
        turn_on(page, 'idle-' + name)
        switch(other, 'kim', 'idle-other-' + name)
        turn_on(other)
        before = subscription(other), state.device
        pushes = len(state.pushes)
        account(page, 'sam').wait_for()
        (page.get_by_label(name) if name == 'Show titles' else page.get_by_role('button', name=name, exact=True).last).click()
        only(page, 'kim')
        kept(state, other, before)
        assert len(state.pushes) == pushes, (name, state.pushes)

def push_question(page, other, state):
    """The browser asks for permission. By the time it is granted the account is another one."""
    visit(page, 'ask', 'tools/account')
    button = page.get_by_role('button', name='Turn on for this device')
    button.wait_for()
    page.evaluate('window.ask = true')
    button.click()
    page.wait_for_function('!!window.answer')
    switch(other, 'kim', 'ask-other')
    page.evaluate('window.answer()')
    only(page, 'kim')
    kept(state, page, (None, None))

def push_question_kept(page, other, state):
    """The same, but the second account did turn push on. It keeps its own subscription."""
    visit(page, 'kept', 'tools/account')
    page.get_by_role('button', name='Turn on for this device').wait_for()
    page.evaluate('window.ask = true')
    page.get_by_role('button', name='Turn on for this device').click()
    page.wait_for_function('!!window.answer')
    switch(other, 'kim', 'kept-other')
    turn_on(other)
    before = subscription(other), state.device
    page.evaluate('window.answer()')
    only(page, 'kim')
    kept(state, other, before)

def push_register_late(page, other, state):
    """The answer about the first subscription, good or bad, says nothing about the second one."""
    for status in (None, 500):
        state.user, state.device = 'sam', None
        visit(page, f'register-{status}', 'tools/account')
        state.hold = ['PUT me/push']
        page.get_by_role('button', name='Turn on for this device').click()
        page.wait_for_function("!!localStorage.getItem('fake-subscription')")
        page.wait_for_timeout(100)
        switch(other, 'kim', f'register-other-{status}')
        turn_on(other)
        mine = subscription(other)
        assert state.release(status) == 1
        # The mock knows one device. The server keeps both, each for its own address.
        state.device = ('kim', mine, False)
        kept(state, other, (mine, state.device))

def push_check(page, other, state):
    """An old answer about the first subscription must not end the second one."""
    turn_on(page)
    state.hold = ['POST me/push/check']
    visit(page, 'check', 'tools/overview')
    reveal(page)
    page.get_by_text(REASON).wait_for()
    switch(other, 'kim', 'check-other')
    turn_on(other)
    before = subscription(other), state.device
    held, state.held = state.held, []
    assert len(held) == 1
    held[0][1].fulfill(json=dict(active=False, showTitles=False))
    kept(state, other, before)

def shown_messages(page, other, state):
    """Messages on the lock screen and the subscription end with the account, also without a sign-out."""
    turn_on(page)
    page.evaluate(SHOW)
    switch(other, 'kim', 'shown-other')
    assert page.evaluate("localStorage.getItem('shown')") is None and subscription(page) is None
    state.user = 'sam'
    turn_on(page, 'shown-again')
    page.evaluate(SHOW)
    state.user = 'kim'
    look(page)
    only(page, 'kim')
    page.wait_for_function("!localStorage.getItem('shown') && !localStorage.getItem('fake-subscription')")
    assert state.device is None

def expired(page, other, state):
    """Same tab, no sign-out: the session ends, and a late refusal belongs to the first account."""
    visit(page, 'expired', 'tools/overview')
    reveal(page)
    page.get_by_text(REASON).wait_for()
    state.hold = ['POST me/notices/read']
    page.get_by_role('button', name='Mark Sam Secret as read').click()
    page.wait_for_timeout(100)
    state.user = None
    look(page)
    page.locator('[name=email]').wait_for()
    assert 'sam' not in page.locator('body').inner_text().lower()
    sign_in(page, 'kim')
    reveal(page)
    page.get_by_text('Kim Secret').wait_for()
    assert state.release(401) == 1
    settle(page)
    only(page, 'kim')
    assert not state.reads
