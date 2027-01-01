"""Someone else signs in while a page is still open. What that page changes stays with its own account."""
from urllib.parse import urlsplit

from browser_helpers import check_width

BASE = 'http://127.0.0.1:43337/?qa=stale#/'
FILMS = {'1': 'Glass Harbor', '2': 'Silver Road'}

def check_stale_tab(page):
    page.goto('about:blank')  # This tab would go on asking for the real account.
    for run in (profile, watchlist, requests, same_account, unknown, back_as_sam, two_windows, sign_out,
            signed_in_again, late_answer):
        server = Server()
        context = page.context.browser.new_context(viewport=dict(width=1280, height=845))
        context.route('**/api/v1/**', server.handle)
        tab, broken = context.new_page(), []
        tab.set_default_timeout(12000)
        tab.on('pageerror', lambda error: broken.append(str(error)))
        try:
            run(tab, server)
            assert not broken, broken
        except Exception as error:
            raise AssertionError(run.__name__) from error
        finally:
            context.close()

class Server:
    """One cookie for all tabs. Refuses changes that name another session, as the real one does."""
    def __init__(self):
        self.users = {name: dict(id=f'00000000-0000-0000-0000-00000000000{n}', email=name + '@example.test',
            fullName=name.title(), isAdmin=False) for n, name in enumerate(('sam', 'kim'), 1)}
        self.lists = {name: {'1': 'saved', '2': 'requested'} for name in self.users}
        self.logins, self.down, self.changes, self.refused = 0, False, [], []
        self.hold, self.held = False, []
        self.sign_in('sam')

    def sign_in(self, name):
        self.user, self.logins = name, self.logins + 1

    def me(self):
        return dict(self.users[self.user], session=f'{self.user}-{self.logins}')

    def cards(self, state):
        return dict(items=[dict(mediaType='movie', externalId=n, title=FILMS[n], year=2024, section='movies', id=None,
            status='pending', available=False, inQueue=False, createdAt='2026-12-20T10:00:00Z', posterUrl=None,
            genres=None, votes=None) for n, s in self.lists[self.user].items() if s == state])

    def handle(self, route):
        request = route.request
        path, change = urlsplit(request.url).path.removeprefix('/api/v1/'), request.method != 'GET'
        if path == 'login':
            self.sign_in(request.post_data_json['email'].split('@')[0])
            return route.fulfill(json=dict(user=self.me()))
        if path == 'me' and self.hold:
            return self.held.append((route, self.me()))
        if not self.user:
            return route.fulfill(status=401, body='')
        if path == 'me':
            return route.fulfill(status=503, body='') if self.down else route.fulfill(json=self.me())
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=False, media=['movies']))
        if path == 'watch-providers/batch':
            return route.fulfill(json=dict(items={}))
        if change:
            # The web client always says whose page a change comes from.
            named, key = request.headers.get('x-hamster-session'), request.method + ' ' + path
            assert named, key
            if named != self.me()['session']:
                self.refused.append(key)
                return route.fulfill(status=412, body='')
            self.changes.append((self.user, key))
            mine, n = self.lists[self.user], path.split('/')[-1]
            if path.startswith('watchlist/'):
                mine.pop(n)
            elif path.startswith('me/requests/'):
                mine[n] = 'requested' if request.method == 'PUT' else 'saved'
            elif path == 'user/profile':
                self.users[self.user]['fullName'] = request.post_data_json['fullName']
                return route.fulfill(json=dict(librarySorts={}))
            elif path == 'logout':
                self.user = None
            return route.fulfill(status=204)
        answers = {'user/profile': dict(self.users[self.user], librarySorts={}), 'movies': [],
            'me/watchlist': self.cards('saved'), 'me/requests': self.cards('requested')}
        route.fulfill(json=answers[path]) if path in answers else route.fulfill(status=404, json={})

def visit(tab, route):
    tab.goto(BASE + route)
def name(tab, text):
    field = tab.locator('[name=fullName]')
    field.fill(text)
    field.locator('xpath=ancestor::form').get_by_role('button', name='Save').click()
def notice(tab):
    dialog = tab.get_by_role('dialog', name='Change not saved')
    dialog.get_by_text('Your change was not saved to either account.').wait_for()
    return dialog
def untouched(server):
    assert not server.changes, server.changes
    assert server.users['kim']['fullName'] == 'Kim' and server.lists['kim'] == {'1': 'saved', '2': 'requested'}

def profile(tab, server):
    visit(tab, 'tools/account')
    tab.locator('[name=fullName]').wait_for()
    server.sign_in('kim')
    name(tab, 'Samuel')
    for size in (dict(width=1280, height=845), dict(width=320, height=640)):
        tab.set_viewport_size(size)
        dialog = notice(tab)
        check_width(tab)
        assert dialog.evaluate('e => e.scrollWidth <= e.clientWidth')
    # Staying keeps what was typed and says next to it that it was not saved.
    dialog.get_by_role('button', name='Stay on this page').click()
    dialog.wait_for(state='detached')
    assert tab.locator('[name=fullName]').input_value() == 'Samuel'
    tab.get_by_text('Not saved. This browser is now signed in as Kim, not Sam.').wait_for()
    untouched(server)

def watchlist(tab, server):
    visit(tab, 'tools/watchlist')
    remove = tab.get_by_role('button', name='Remove Glass Harbor')
    remove.wait_for()
    server.sign_in('kim')
    remove.click()
    notice(tab).get_by_role('button', name='Continue as Kim').click()
    tab.locator('.desktop-sidebar .account-trigger').filter(has_text='Kim').wait_for()
    assert not tab.locator('dialog[open]').count()
    untouched(server)
    visit(tab, 'tools/watchlist')
    remove.click()
    tab.get_by_role('heading', name='Saved titles').wait_for()
    remove.wait_for(state='detached')
    assert server.changes == [('kim', 'DELETE watchlist/movie/1')], server.changes

def requests(tab, server):
    visit(tab, 'tools/watchlist')
    tab.get_by_role('button', name='Request', exact=True).click()
    send = tab.get_by_role('button', name='Send request')
    send.wait_for()
    server.sign_in('kim')
    send.click()
    # Over the dialog that the change was made in, which is still there afterwards.
    notice(tab).get_by_role('button', name='Stay on this page').click()
    send.wait_for()
    visit(tab, 'requests')
    tab.reload()  # Kim's own page now.
    tab.get_by_role('button', name='Move to saved').wait_for()
    server.sign_in('sam')
    tab.get_by_role('button', name='Move to saved').click()
    notice(tab).get_by_role('button', name='Continue as Sam').wait_for()
    untouched(server)

def same_account(tab, server):
    """Signing in again, or enrolling the browser, replaces the session but not the person."""
    visit(tab, 'tools/watchlist')
    remove = tab.get_by_role('button', name='Remove Glass Harbor')
    remove.wait_for()
    server.sign_in('sam')
    remove.click()
    remove.wait_for(state='detached')
    assert not tab.locator('dialog[open]').count()
    assert server.refused == ['DELETE watchlist/movie/1'], server.refused
    assert server.changes == [('sam', 'DELETE watchlist/movie/1')], server.changes
    visit(tab, 'tools/account')
    name(tab, 'Samuel')
    tab.wait_for_function('document.querySelector("[name=fullName]").value === "Samuel"')
    tab.wait_for_timeout(200)
    assert server.changes[1:] == [('sam', 'PUT user/profile')] and len(server.refused) == 1

def unknown(tab, server):
    """While nobody can say who is signed in, nothing is sent again."""
    visit(tab, 'tools/watchlist')
    remove = tab.get_by_role('button', name='Remove Glass Harbor')
    remove.wait_for()
    server.sign_in('sam')
    server.down = True
    remove.click()
    tab.get_by_text('Not saved. Hamster couldn’t check who is signed in. Try again.').wait_for()
    assert not server.changes and not tab.locator('dialog[open]').count()
    server.down = False
    remove.click()
    remove.wait_for(state='detached')
    assert server.changes == [('sam', 'DELETE watchlist/movie/1')], server.changes

def back_as_sam(tab, server):
    """The way out that the notice names: sign in again elsewhere, then repeat the change."""
    visit(tab, 'tools/account')
    tab.locator('[name=fullName]').wait_for()
    server.sign_in('kim')
    name(tab, 'Samuel')
    notice(tab).get_by_role('button', name='Close').click()
    server.sign_in('sam')
    tab.locator('[name=fullName]').locator('xpath=ancestor::form').get_by_role('button', name='Save').click()
    tab.wait_for_timeout(300)
    assert server.changes == [('sam', 'PUT user/profile')], server.changes
    assert server.users['sam']['fullName'] == 'Samuel' and server.users['kim']['fullName'] == 'Kim'

def two_windows(tab, server):
    """Both stay in view, so neither hears of a return to its tab."""
    visit(tab, 'tools/watchlist')
    tab.get_by_role('button', name='Remove Glass Harbor').wait_for()
    server.sign_in('kim')
    other = tab.context.new_page()
    other.set_default_timeout(12000)
    visit(other, 'tools/watchlist')
    other.get_by_role('button', name='Remove Glass Harbor').wait_for()
    tab.get_by_role('button', name='Remove Glass Harbor').click()
    notice(tab)
    untouched(server)
    other.get_by_role('button', name='Remove Glass Harbor').click()
    other.get_by_role('button', name='Remove Glass Harbor').wait_for(state='detached')
    assert server.changes == [('kim', 'DELETE watchlist/movie/1')], server.changes
    assert server.lists['sam'] == {'1': 'saved', '2': 'requested'}

def sign_out(tab, server):
    """The button of Sam's page does not end Kim's session. On Kim's page it does."""
    visit(tab, 'tools/account')
    leave = tab.locator('.desktop-sidebar').get_by_role('button', name='Sign out', exact=True)
    leave.wait_for()
    server.sign_in('kim')
    leave.click()
    notice(tab).get_by_role('button', name='Continue as Kim').click()
    tab.locator('.desktop-sidebar .account-trigger').filter(has_text='Kim').wait_for()
    assert server.user == 'kim'
    leave.click()
    tab.locator('[name=email]').wait_for()
    assert server.changes == [('kim', 'POST logout')], server.changes

def sign_in_here(tab):
    tab.locator('[name=email]').fill('sam@example.test')
    tab.locator('[name=password]').fill('password-of-sam')
    tab.locator('[name=password]').press('Enter')
    tab.locator('.desktop-sidebar .account-trigger').filter(has_text='Sam').wait_for()

def signed_in_again(tab, server):
    """The notice belongs to the sign-in it was shown in, not to the next one of the same person."""
    visit(tab, 'tools/account')
    tab.locator('[name=fullName]').wait_for()
    server.sign_in('kim')
    name(tab, 'Samuel')
    notice(tab)
    server.user = None  # Kim signs out in another tab, and this page finds out.
    visit(tab, 'tools/watchlist')
    tab.locator('[name=email]').wait_for()
    assert not tab.locator('dialog[open]').count()
    sign_in_here(tab)
    remove = tab.get_by_role('button', name='Remove Glass Harbor')
    remove.wait_for()
    tab.wait_for_timeout(200)
    assert not tab.locator('dialog[open]').count(), 'An obsolete notice came back'
    untouched(server)
    remove.click()
    remove.wait_for(state='detached')
    assert server.changes == [('sam', 'DELETE watchlist/movie/1')], server.changes

def late_answer(tab, server):
    """Who was signed in is only known after this page signed out and in again."""
    visit(tab, 'tools/watchlist')
    remove = tab.get_by_role('button', name='Remove Glass Harbor')
    remove.wait_for()
    server.sign_in('kim')
    server.hold = True
    with tab.expect_request('**/api/v1/me'):
        remove.click()
    for _ in range(40):
        if server.held:
            break
        tab.wait_for_timeout(50)
    (route, kim), = server.held
    server.user, server.hold = None, False
    visit(tab, 'requests')
    sign_in_here(tab)
    with tab.expect_response('**/api/v1/me'):
        route.fulfill(json=kim)
    tab.wait_for_timeout(200)
    assert not tab.locator('dialog[open]').count(), 'A late answer opened an obsolete notice'
    untouched(server)
