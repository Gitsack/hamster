from urllib.parse import urlsplit

ROOT = 'http://127.0.0.1:43337/'
TITLE = '00000000-0000-4000-8000-0000000000b1'

def check_session_check(page):
    """Sign-in is offered only when the server says nobody is signed in. Other failures can be retried."""
    people = {name: dict(id=f'00000000-0000-4000-8000-0000000000{n}', email=f'{name}@example.test',
                         fullName=name, isAdmin=False) for n, name in enumerate(('ann', 'bob'), 10)}
    # Who the cookie belongs to, and how the next identity checks fail.
    now = dict(user='ann', me=None)
    asked = []
    held = []

    def me(route, user, how):
        if how == 'offline':
            return route.abort('internetdisconnected')
        if how == 'page':
            return route.fulfill(content_type='text/html', body='<h1>Log in to the hotel Wi-Fi</h1>')
        if how == 'nobody':
            return route.fulfill(json={})
        if how or not user:
            return route.fulfill(status=how or 401, body='')
        route.fulfill(json=people[user])
    def mock(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        asked.append(path)
        if path == 'me':
            if now['me'] == 'slow':
                return held.append((route, now['user']))
            return me(route, now['user'], now['me'])
        if path == 'login':
            now['user'] = route.request.post_data_json['email'].split('@')[0]
            return route.fulfill(json=dict(user=people[now['user']]))
        if path == 'logout':
            now['user'] = None
            return route.fulfill(status=204)
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=False, jobs=False, media=['movies']))
        if path == 'user/profile':
            return route.fulfill(json=dict(librarySorts={}))
        if path == 'movies':
            return route.fulfill(json=[dict(id=TITLE, title='Only for ' + now['user'], year=2000,
                                            requested=False, genres=[], hasFile=True)])
        return route.fulfill(json=[]) if path in ('queue', 'user/resume') else route.abort()
    page.context.route('**/api/v1/**', mock)

    form = page.locator('form [name=email]')
    failure = page.locator('.load-failure')
    alert = failure.get_by_role('alert')
    retry = failure.get_by_role('button')
    def visit(name, me, tab=page):
        now['me'] = me
        asked.clear()
        tab.goto(f'{ROOT}?qa=check-{name}#/movies')
    def refused(*parts, never=()):
        """The failure is explained, and nothing but the identity was asked for or shown."""
        alert.wait_for()
        text = page.locator('body').inner_text()
        assert 'Couldn’t open Hamster' in text and all(part in text for part in parts), text
        assert not any(part in text for part in ('Only for', 'Failed to fetch', 'Sign in') + tuple(never)), text
        assert not form.count() and not page.locator('.shell').count()
        assert set(asked) <= {'me'}, asked
    def sees(user, tab=page):
        tab.get_by_text('Only for ' + user, exact=True).wait_for()
        assert not tab.locator('.load-failure').count() and not tab.locator('form [name=email]').count()
    def focused(locator):
        return locator.evaluate('e => e === document.activeElement')

    network = ('not answering', 'connection', 'taking too long')
    failures = [(503, ('not ready (error 503)',), network), ('offline', ('Hamster is not answering',), ('error 5',)),
                (500, ('error 500',), network), (403, ('do not have permission',), network),
                ('page', ('could not be read',), network), ('nobody', ('could not be read',), network)]
    for width, height in ((1280, 845), (390, 787), (320, 640)):
        page.set_viewport_size(dict(width=width, height=height))
        for how, says, never in failures:
            page.emulate_media(color_scheme='dark' if how == 'offline' else 'light')
            visit(f'{width}-{how}', how)
            refused(*says, never=never)
            assert page.evaluate('document.documentElement.scrollWidth <= innerWidth')
            box = retry.bounding_box()
            assert box['height'] >= (44 if width < 640 else 36) and box['y'] + box['height'] <= height, box
        # Keyboard only: Retry is the first stop, stays focused when it fails again, and recovers.
        page.keyboard.press('Tab')
        assert focused(retry)
        now['me'] = 503
        page.keyboard.press('Enter')
        failure.get_by_text('error 503').wait_for()
        assert focused(retry)
        now['me'] = None
        page.keyboard.press('Enter')
        sees('ann')
        assert page.url.endswith('#/movies') and focused(page.locator('main'))
        # Nobody is signed in: the form, at once or after a failure, and signing in works.
        now['user'] = None
        visit(f'{width}-guest', None)
        form.wait_for()
        assert not failure.count() and set(asked) == {'me'}, asked
        visit(f'{width}-guest-later', 503)
        refused()
        now['me'] = None
        retry.focus()
        page.keyboard.press('Enter')
        form.wait_for()
        assert focused(form)
        form.fill('ann@example.test')
        page.locator('[name=password]').fill('secret')
        page.keyboard.press('Enter')
        sees('ann')
    page.emulate_media(color_scheme=None)

    # The connection returns: no click needed.
    visit('online', 'offline')
    refused()
    now['me'] = None
    page.evaluate("window.dispatchEvent(new Event('online'))")
    sees('ann')

    # Another tab changes the account while the server cannot say to whom. The old titles go,
    # and that is no reason to offer the sign-in form.
    other = page.context.new_page()
    visit('other', None, other)
    sees('ann', other)
    now.update(user='bob', me=503)
    asked.clear()
    other.evaluate("id => localStorage.setItem('hamster.session', id)", people['bob']['id'])
    refused('not ready')
    now['me'] = None
    retry.click()
    sees('bob')
    # The same when it signs out. Once the server answers, that is confirmed.
    now.update(user=None, me=503)
    asked.clear()
    other.evaluate("localStorage.setItem('hamster.session', '')")
    refused('not ready')
    now['me'] = None
    retry.click()
    form.wait_for()

    # The other tab signs out and in again before the first check is answered. Only the last one counts.
    for late in (None, 'ann'):
        now.update(user='ann', me=None)
        visit(f'overtaken-{late}', None)
        sees('ann')
        other.evaluate("id => localStorage.setItem('hamster.session', id)", people['ann']['id'])
        now['me'] = 'slow'
        for count, (user, key) in enumerate(((late, ''), ('bob', people['bob']['id'])), 1):
            now['user'] = user
            other.evaluate("id => localStorage.setItem('hamster.session', id)", key)
            for _ in range(50):
                page.wait_for_timeout(50)
                if len(held) == count:
                    break
        assert [user for _, user in held] == [late, 'bob'], held
        for route, user in held:
            try:
                me(route, user, None)
            except Exception:
                pass  # The page gave up on it.
            page.wait_for_timeout(100)
        held.clear()
        sees('bob')
    other.close()

    # Signing out itself ends at the form, or at Retry when the server went away meanwhile.
    page.set_viewport_size(dict(width=1280, height=845))
    for me_after in (None, 503):
        now['user'] = 'ann'
        visit(f'out-{me_after}', None)
        sees('ann')
        now['me'] = me_after
        with page.expect_navigation(url=ROOT):
            page.locator('.desktop-sidebar').get_by_role('button', name='Sign out').click()
        form.wait_for() if not me_after else alert.wait_for()
        assert 'Only for' not in page.content() and form.count() == (0 if me_after else 1)

    # No answer at all: the wait ends, and an answer that comes later changes nothing.
    page.clock.install()
    now['user'] = 'ann'
    for width in (1280, 390):
        page.set_viewport_size(dict(width=width, height=787))
        visit(f'slow-{width}', 'slow')
        page.get_by_role('status').get_by_text('Opening library').wait_for()
        page.clock.fast_forward(9000)
        assert not failure.count() and not form.count()
        page.clock.fast_forward(1500)
        refused('taking too long')
        retry.click()
        failure.get_by_role('button', name='Retrying…').wait_for()
        assert not form.count()
        page.clock.fast_forward(10500)
        refused('taking too long')
        now.update(user='bob', me=None)
        retry.click()
        sees('bob')
        for route, user in held:
            try:
                me(route, user, None)
            except Exception:
                pass  # The page gave up on it.
        held.clear()
        page.clock.run_for(500)
        sees('bob')
        now['user'] = 'ann'
    page.evaluate("localStorage.removeItem('hamster.session')")
    page.context.unroute('**/api/v1/**', mock)
