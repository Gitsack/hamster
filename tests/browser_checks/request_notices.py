"""Answers to a person's own requests: seen once, played in one tap, private on a shared browser."""
import io
import re
import wave
from urllib.parse import urlsplit

from player_helpers import ranged

BASE = 'http://127.0.0.1:43337/?qa=notices'

def uid(n):
    return f'00000000-0000-0000-0000-00000000e{n:03}'

def row(n, media, title, answer='ready', play=None, reason=None, seasons=(), item=True):
    section = dict(movie='movies', tv='tvshows', album='albums', book='books')[media]
    return dict(id=uid(n), mediaType=media, title=title, art=None, section=section if item else None,
        item=uid(100 + n) if item else None, answer=answer, reason=reason, play=play,
        seasons=[dict(season=s, present=p, total=t, complete=c) for s, p, t, c in seasons],
        requests=[dict(id=uid(n), askedAt=str(n), marks={answer: 1})])

def files(kind, *names, **values):
    return dict(kind=kind, files=[dict(id=uid(200 + i), title=name, subtitle='', duration=60)
        for i, name in enumerate(names)], **values)

class Server:
    """What the server keeps per account, so that every page of one account sees the same."""
    def __init__(self):
        audio = io.BytesIO()
        with wave.open(audio, 'wb') as output:
            output.setparams((1, 1, 8000, 0, 'NONE', 'uncompressed'))
            output.writeframes(bytes([128]) * 8000 * 60)
        self.audio = audio.getvalue()
        self.users = {name: dict(id=uid(900 + i), email=name + '@example.test', fullName=name.title(),
            isAdmin=name == 'ada') for i, name in enumerate(('sam', 'kim', 'ada'))}
        self.user = 'sam'
        self.items = dict(sam=[
            row(1, 'album', 'Night Drive', play=files('stream', 'Headlights', 'Exit 9')),
            row(2, 'tv', 'Harbor Watch', 'complete', files('episode', 'Tide', season=1, episode=1),
                seasons=[(1, 8, 8, True), (2, 1, 8, False)]),
            row(3, 'movie', 'Long Night', 'declined', reason='Only in German.\nTry the 2019 version.', item=False),
            row(4, 'book', 'The Orchard', play=files('book', 'The Orchard', readable=True)),
            row(5, 'book', 'Atlas', play=files('book', 'Atlas', readable=False)),
        ], kim=[row(6, 'movie', 'Paper Moons', play=files('movie', 'Paper Moons'))], ada=[])
        self.reads, self.declines, self.pushes = [], [], []
        self.broken = False
        self.device = None  # (account, endpoint, showTitles)
        self.key = None

    def cards(self):
        states = dict(ready='available', complete='available', declined='declined')
        return [dict(mediaType=i['mediaType'], externalId=i['id'][-3:], title=i['title'], year=2024,
            status=states[i['answer']], createdAt='2026-12-20T10:00:00Z', section=i['section'], id=i['item'],
            available=i['answer'] != 'declined', inQueue=False, posterUrl=None, genres=None, votes=None)
            for i in self.asked[self.user]]

    def notices(self):
        return dict(items=self.items[self.user], requests={i['mediaType'] + '/' + i['id'][-3:]:
            dict(play=i['play'], reason=i['reason']) for i in self.asked[self.user]})

    def handle(self, route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        method = route.request.method
        body = route.request.post_data_json if method != 'GET' and route.request.post_data else None
        if path == 'me':
            return route.fulfill(json=self.users[self.user])
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=True, media=['movies', 'tv', 'music', 'books']))
        if path == 'me/notices':
            return route.fulfill(json=self.notices())
        if path == 'me/notices/read':
            if self.broken:
                return route.fulfill(status=500, json=dict(error='No'))
            self.reads.append([r['id'] for r in body['requests']])
            self.items[self.user] = [i for i in self.items[self.user] if i['id'] not in self.reads[-1]]
            return route.fulfill(status=204)
        if path == 'me/requests':
            return route.fulfill(json=dict(items=self.cards()))
        if path == 'requests/pending':
            return route.fulfill(json=dict(items=[] if self.declines else [dict(mediaType='movie', externalId='77',
                title='City Lights', year=2024, status='pending', createdAt='2026-12-20T10:00:00Z', section=None,
                id=None, available=False, inQueue=False, posterUrl=None, genres=None, votes=2)]))
        if path == 'requests/decline':
            self.declines.append(body)
            return route.fulfill(status=204)
        if path == 'me/push/check':
            mine = self.device and self.device[:2] == (self.user, body['endpoint'])
            if not mine:
                self.device = None
            return route.fulfill(json=dict(active=bool(mine), showTitles=bool(mine and self.device[2])))
        if path == 'me/push' and method == 'GET':
            return route.fulfill(json=dict(key=self.key))
        if path == 'me/push':
            self.pushes.append(method)
            self.device = (self.user, body['endpoint'], body['showTitles']) if method == 'PUT' else None
            return route.fulfill(status=204)
        if path == 'me/push/test':
            self.pushes.append('TEST')
            return route.fulfill(status=204)
        if path == 'settings/push':
            if body:
                self.key = 'BA' if body['enabled'] else None
                self.contact = body['contact']
            return route.fulfill(json=dict(enabled=bool(self.key), contact=getattr(self, 'contact', '')))
        if path == 'logout':
            self.user = 'kim'
            return route.fulfill(status=204)
        if path in ('reports/count',):
            return route.fulfill(json=dict(open=0))
        if path.startswith('playback/stream/'):
            return ranged('audio/wav', self.audio)(route)
        if path == 'movies/' + uid(106):
            return route.fulfill(json=dict(id=uid(106), title='Paper Moons', year=2024, genres=[], hasFile=False))
        if path.startswith('user/') and method == 'PUT':
            return route.fulfill(status=204)
        return route.fallback()

def reveal(tab):
    """The list is part of the first picture or waits to be opened, because it would move the page."""
    notices = tab.locator('.request-notices')
    show = notices.get_by_role('button', name='Show', exact=True)
    show.or_(notices.locator('li')).first.wait_for()
    if show.count():
        show.click()
    notices.locator('li').first.wait_for()

def server():
    state = Server()
    state.asked = {user: list(items) for user, items in state.items.items()}
    return state

# Headless Chromium has no push service, so only the subscription is made up. The worker is real.
SUBSCRIBE = """(() => {
    const key = 'fake-subscription'
    const wrap = endpoint => endpoint && ({endpoint,
        toJSON: () => ({endpoint, keys: {p256dh: 'p', auth: 'a'}}),
        unsubscribe: async () => { localStorage.removeItem(key); return true }})
    PushManager.prototype.getSubscription = async () => wrap(localStorage.getItem(key))
    PushManager.prototype.subscribe = async options => {
        if (!options.userVisibleOnly) throw new Error('silent push')
        localStorage.setItem(key, 'https://push.test/' + Math.random())
        return wrap(localStorage.getItem(key))
    }
})()"""

def check_request_notices(page):
    original = page.viewport_size
    state = server()
    context = page.context
    context.route('**/api/v1/**', state.handle)
    notices = page.locator('.request-notices')
    def rows(where=page):
        return where.locator('.request-notices li strong').all_text_contents()
    def fits(where=page):
        assert where.evaluate('document.documentElement.scrollWidth<=innerWidth'), (where.url, where.viewport_size)
    try:
        page.set_viewport_size(dict(width=390, height=844))
        page.goto(BASE + '#/tools/overview')
        page.get_by_role('heading', name='Your requests').wait_for()
        reveal(page)
        assert rows() == ['Night Drive', 'Harbor Watch', 'Long Night', 'The Orchard'], rows()
        page.get_by_role('button', name='Show 1 more').click()
        assert len(rows()) == 5
        notices.get_by_text('Season 1 complete · Season 2: 1 of 8 episodes ready').wait_for()
        assert 'Only in German.' in notices.locator('q').inner_text()
        # First on a phone, before the library status, and reachable with a thumb.
        assert notices.evaluate("""e => e.getBoundingClientRect().top
            < document.querySelector('.home-status').getBoundingClientRect().top""")
        badge = page.locator('.tab-bar .notice-badge')
        assert badge.inner_text().startswith('5')
        for width in (320, 390, 1280):
            page.set_viewport_size(dict(width=width, height=844))
            for scheme in ('light', 'dark'):
                page.emulate_media(color_scheme=scheme)
                fits()
                assert notices.locator('li').evaluate_all('els => els.every(e => e.scrollWidth <= e.clientWidth)')
            # Every button of a row stays beside or below its title, never alone on a line.
            assert notices.locator('.notice-head').evaluate('e => e.scrollHeight <= e.clientHeight'), width
            assert notices.locator('li').evaluate_all('''els => els.every(e => {
                const top = s => e.querySelector(s)?.getBoundingClientRect()
                const x = top(':scope > .icon'), text = top(':scope > :first-child')
                return x.left >= text.right - 1 && x.top < text.bottom})''')
        page.emulate_media(color_scheme='light')
        # The personal badge never sits on the shared activity.
        assert page.locator('.desktop-sidebar .notice-badge').count() == 1
        assert page.locator('.desktop-sidebar a', has=page.locator('.notice-badge')).get_attribute('href') == '#/requests'

        # One tap plays the whole album and answers the notice.
        page.get_by_role('button', name='Play Night Drive', exact=True).click()
        page.get_by_role('button', name='Pause', exact=True).wait_for()
        assert page.locator('.queue-select').inner_text().startswith('1/2')
        page.locator('.request-notices li').filter(has_text='Night Drive').wait_for(state='detached')
        page.wait_for_function("document.activeElement.getAttribute('aria-label') === 'Play Harbor Watch season 1 episode 1'")
        page.get_by_role('button', name='Close player').click()

        # Another device of the same account, opened before and after.
        tablet = context.new_page()
        tablet.goto(BASE + '#/requests')
        tablet.get_by_role('heading', name='Answers', exact=True).wait_for()
        reveal(tablet)
        assert rows(tablet) == ['Harbor Watch', 'Long Night', 'The Orchard', 'Atlas'], rows(tablet)
        card = tablet.locator('.watchlist > ul > li')
        assert card.filter(has_text='Long Night').locator('.watch-reason').inner_text().startswith('Only in German.')
        assert card.filter(has_text='Night Drive').get_by_role('button', name='Play Night Drive').count() == 1
        download = card.filter(has_text='Atlas').get_by_role('link', name='Download Atlas')
        assert download.get_attribute('href') == '/api/v1/files/books/' + uid(200) + '/download'

        # Keyboard: marking one as read moves to the next row.
        page.get_by_role('button', name='Mark Harbor Watch as read').focus()
        page.keyboard.press('Enter')
        page.locator('.request-notices li').filter(has_text='Harbor Watch').wait_for(state='detached')
        page.wait_for_function("document.activeElement.getAttribute('aria-label') === 'Mark Long Night as read'")
        tablet.reload()
        tablet.get_by_role('heading', name='Answers', exact=True).wait_for()
        reveal(tablet)
        assert rows(tablet) == ['Long Night', 'The Orchard', 'Atlas'], rows(tablet)
        tablet.close()

        # A refused write brings the notices back and says so.
        state.broken = True
        page.get_by_role('button', name='Mark all read').click()
        page.get_by_text('Couldn’t mark that as read').wait_for()
        page.locator('.request-notices li').nth(2).wait_for()
        assert len(rows()) == 3
        state.broken = False
        page.get_by_role('button', name='Mark all read').click()
        notices.get_by_text('No new answers', exact=True).wait_for()
        assert not rows()
        assert not page.locator('.notice-badge').count()
        assert state.reads == [[uid(1)], [uid(2)], [uid(3), uid(4), uid(5)]], state.reads

        # Someone else sees only their own. Opening the title counts as reading.
        state.user = 'kim'
        page.goto(BASE + '-kim#/tools/overview')
        reveal(page)
        assert rows() == ['Paper Moons'], rows()
        page.locator('.request-notices li > a').click()
        page.locator('dialog h3').get_by_text('Paper Moons', exact=True).wait_for()
        page.wait_for_function("!document.querySelector('.notice-badge')")
        assert state.reads[-1] == [uid(6)]

        # Administrators may say why, and can change their mind.
        state.user = 'ada'
        page.set_viewport_size(dict(width=390, height=844))
        page.goto(BASE + '-ada#/tools/watchlist/pending')
        page.get_by_role('button', name='Decline', exact=True).click()
        dialog = page.get_by_role('dialog', name='Decline this request?')
        dialog.get_by_label('Reason (optional)').fill('  Too long. ')
        dialog.get_by_text('The 2 people who asked see this').wait_for()
        assert dialog.evaluate('e => e.scrollWidth <= e.clientWidth')
        page.keyboard.press('Escape')
        dialog.wait_for(state='detached')
        assert not state.declines
        page.get_by_role('button', name='Decline', exact=True).click()
        dialog.get_by_label('Reason (optional)').fill('  Too long. ')
        dialog.get_by_role('button', name='Decline request').click()
        page.get_by_text('City Lights declined.', exact=True).wait_for()
        assert state.declines == [dict(mediaType='movie', externalId='77', reason='Too long.')], state.declines

        check_push(page, state)
    finally:
        context.unroute('**/api/v1/**', state.handle)
        page.set_viewport_size(original)

def check_push(page, state):
    section = page.locator('.push-settings')
    # Off on the server: members are sent to an administrator, who finds the switch.
    page.goto(BASE + '-push#/tools/account')
    section.get_by_role('link', name='Turn them on in Settings').click()
    page.get_by_label('Allow push notifications').check()
    page.get_by_label('Contact for push services').fill('https://hamster.example.test')
    page.locator('.push-server').get_by_role('button', name='Save').click()
    page.get_by_text('Everyone can now turn notifications on').wait_for()

    # Blocked by the person: Hamster explains and never asks on its own.
    state.user = 'sam'
    page.add_init_script(SUBSCRIBE)
    page.add_init_script("""window.asked = 0
        window.permission = localStorage.getItem('permission') || 'default'
        Object.defineProperty(Notification, 'permission', {get: () => window.permission})
        Notification.requestPermission = async () => { window.asked++; return window.permission = 'granted' }""")
    page.evaluate("localStorage.setItem('permission', 'denied')")
    page.goto(BASE + '-sam#/tools/account')
    section.get_by_text('Notifications are blocked for this site.').wait_for()
    section.get_by_text('You always find answers on your dashboard').wait_for()
    page.evaluate("localStorage.removeItem('permission')")
    page.reload()
    turn_on = section.get_by_role('button', name='Turn on for this device')
    turn_on.wait_for()
    assert page.evaluate('window.asked') == 0 and not state.pushes
    turn_on.click()
    titles = section.get_by_label('Show titles')
    titles.wait_for()
    assert page.evaluate('window.asked') == 1
    assert not titles.is_checked(), 'Titles stay off the lock screen until chosen'
    assert state.device[0] == 'sam' and state.device[2] is False
    section.get_by_role('button', name='Send a test').click()
    section.get_by_text('Test sent.').wait_for()
    titles.click()
    section.get_by_text('Messages now name the title.').wait_for()
    assert titles.is_checked() and state.device[2] is True
    for width in (320, 1280):
        page.set_viewport_size(dict(width=width, height=844))
        assert page.evaluate('document.documentElement.scrollWidth<=innerWidth')

    # Headless Chromium denies notifications, so web/sw.test.mjs covers what the worker shows.
    page.wait_for_function("navigator.serviceWorker.controller?.scriptURL.endsWith('/sw.js')")
    manifest = page.evaluate("async () => (await fetch(document.querySelector('[rel=manifest]').href)).json()")
    for icon in manifest['icons']:
        assert page.evaluate("async src => (await fetch(src)).headers.get('content-type')", icon['src']) == 'image/png'

    # Signing out ends the messages and clears what is on the screen. Nobody inherits them.
    page.set_viewport_size(dict(width=1280, height=844))
    page.locator('.desktop-sidebar').get_by_role('button', name='Sign out').click()
    page.wait_for_url(re.compile(r'43337/$|43337/#'))
    page.locator('.desktop-sidebar .account-trigger').filter(has_text='Kim').wait_for()
    assert state.pushes[-1] == 'DELETE' and state.device is None
    assert page.evaluate("localStorage.getItem('fake-subscription')") is None

    # Without a sign-out the next account ends them when it opens Hamster.
    state.user, state.device = 'kim', ('sam', 'https://push.test/left', False)
    page.evaluate("localStorage.setItem('fake-subscription', 'https://push.test/left')")
    page.goto(BASE + '-left#/tools/account')
    page.get_by_role('button', name='Turn on for this device').wait_for()
    assert state.device is None and page.evaluate("localStorage.getItem('fake-subscription')") is None

EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/me/notices/read', 500)]
