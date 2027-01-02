from urllib.parse import urlsplit

ROOT = 'http://127.0.0.1:43337/'
API = ROOT + 'api/v1/'
TITLE = '00000000-0000-4000-8000-0000000000a1'
# The mocked refusals below, each answered once to the first tab.
EXPECTED_ERRORS = [(API + 'movies', 401), (API + 'movies', 403), (API + 'movies', 503),
                   (API + 'movies/' + TITLE, 401)]
TRACKS = 'tracks/files'

def check_library_session(page):
    """Titles and tracks end with the account that saw them. A passing failure does not end them."""
    people = {name: dict(id=f'00000000-0000-4000-8000-00000000000{n}', email=f'{name}@example.test',
                         fullName=name, isAdmin=admin)
              for n, (name, admin) in enumerate(dict(ann=True, bob=False).items(), 1)}
    # The account behind the shared cookie, and an optional failure per path.
    now = dict(user='ann')
    fail = {}
    held = []
    hold = set()

    def reply(route, path, user, status=None):
        if status == 'down':
            return route.abort('connectionrefused')
        if status or not user:
            return route.fulfill(status=status or 401, body='')
        name = f'Only for {user}'
        song = dict(id=TITLE, title=name + ' song', artist='Daybreak', album=None, duration=60)
        row = dict(id=TITLE, title=name, name=name, year=2000, requested=False, genres=[], hasFile=True)
        route.fulfill(json=[song] if path == TRACKS else row if path.startswith('movies/') else [row])
    def mock(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path == 'me':
            status = fail.get('me') or (None if now['user'] else 401)
            return route.fulfill(status=status, body='') if status else route.fulfill(json=people[now['user']])
        if path == 'login':
            now['user'] = route.request.post_data_json['email'].split('@')[0]
            return route.fulfill(json=dict(user=people[now['user']]))
        if path == 'logout':
            now['user'] = None
            return route.fulfill(status=204)
        if path in ('movies', 'albums', TRACKS) or path.startswith('movies/'):
            if path in hold:
                return held.append((route, path, now['user']))
            return reply(route, path, now['user'], fail.get(path))
        # Nothing else may use the real session behind these made-up accounts.
        if path in ('capabilities', 'user/profile'):
            return route.fulfill(json=dict(writable=False, jobs=False, media=['movies', 'music'], librarySorts={}))
        return route.fulfill(json=[]) if path in ('queue', 'user/resume') else route.abort()
    page.context.route('**/api/v1/**', mock)

    refresh = page.get_by_role('button', name='Refresh library')
    form = page.locator('form [name=email]')
    failure = page.locator('.load-failure')
    def visit(tab, name, route='movies'):
        tab.goto(f'{ROOT}?qa=session-{name}#/{route}')
    def sees(tab, user, song=False):
        other = 'bob' if user == 'ann' else 'ann'
        tab.get_by_text(f'Only for {user}' + (' song' if song else ''), exact=True).first.wait_for()
        assert f'Only for {other}' not in tab.content()
    def sees_nothing(tab):
        assert 'Only for' not in tab.content()
    def switch(tab, heading):
        page.locator('.library-toolbar').get_by_role('link', name=tab, exact=True).click()
        # Both lists name the same title, so make sure the old one is gone.
        page.locator('main h1').get_by_text(heading, exact=True).wait_for()
    def sign_in(tab, user):
        tab.locator('[name=email]').fill(people[user]['email'])
        tab.locator('[name=password]').fill('secret')
        tab.locator('form .primary').click()
    def settle(tab):
        # Long enough for a mocked answer that must change nothing to reach the screen.
        tab.wait_for_timeout(300)
    def look_again(tab):
        with tab.expect_response('**/api/v1/me'):
            tab.evaluate("document.dispatchEvent(new Event('visibilitychange'))")
        settle(tab)

    # An expired session ends in the sign-in form, and the next account starts from nothing.
    # Details are still loading for the first one. Their late refusal is not about the second.
    visit(page, 'expired')
    sees(page, 'ann')
    hold.add('movies/' + TITLE)
    with page.expect_request('**/api/v1/movies/' + TITLE):
        page.locator('.movie').first.click()
    now['user'] = None
    refresh.evaluate('button => button.click()')
    form.wait_for()
    sees_nothing(page)
    hold.clear()
    sign_in(page, 'bob')
    sees(page, 'bob')
    # The open page may have asked more than once. One late refusal is enough.
    late = held[0]
    with page.expect_response(lambda r: r.url.endswith(TITLE) and r.status == 401):
        reply(*late, 401)
    held.clear()
    settle(page)
    assert not form.count()
    sees(page, 'bob')
    page.keyboard.press('Escape')
    switch('Music', 'Albums')
    page.get_by_role('link', name='Tracks', exact=True).click()
    sees(page, 'bob', song=True)

    # A refusal takes titles away, also from the other lists and from open details.
    now['user'] = 'ann'
    visit(page, 'refused', 'albums')
    sees(page, 'ann')
    switch('Movies', 'Movies')
    page.locator('.movie').first.click()
    page.locator('dialog h3').get_by_text('Only for ann', exact=True).wait_for()
    fail.update({'movies': 403, 'movies/' + TITLE: 'down', 'albums': 'down'})
    refresh.evaluate('button => button.click()')
    page.locator('dialog [role=alert]').wait_for()
    sees_nothing(page)
    page.keyboard.press('Escape')
    failure.get_by_text('do not have permission').wait_for()
    # Losing the connection next does not bring them back.
    fail['movies'] = 'down'
    failure.get_by_role('button').click()
    failure.get_by_text('not answering').wait_for()
    sees_nothing(page)
    switch('Music', 'Albums')
    failure.get_by_role('heading', name='Couldn’t load albums').wait_for()
    sees_nothing(page)
    fail.clear()
    failure.get_by_role('button').click()
    sees(page, 'ann')

    # The same account keeps its titles through failures that pass, and recovers.
    switch('Movies', 'Movies')
    sees(page, 'ann')
    for status in (503, 'down'):
        fail['movies'] = status
        refresh.click()
        failure.get_by_text('error 503' if status == 503 else 'not answering').wait_for()
        sees(page, 'ann')
    fail['me'] = 503
    look_again(page)
    # Nobody sees them until the server knows who came back. One Retry brings back everything.
    cover = page.locator('.withheld')
    cover.get_by_role('alert').wait_for()
    assert 'Only for' not in page.locator('body').inner_text()
    fail.clear()
    cover.get_by_role('button', name='Retry').click()
    cover.wait_for(state='detached')
    failure.wait_for(state='detached')
    sees(page, 'ann')

    # Signing out and in as someone else in another tab reaches this one, also on Tracks.
    other = page.context.new_page()
    for route, song in (('movies', False), ('tools/tracks', True)):
        now['user'] = 'ann'
        visit(page, 'tabs-' + str(song), route)
        sees(page, 'ann', song)
        visit(other, 'other-' + str(song))
        sees(other, 'ann')
        with other.expect_navigation(url=ROOT):
            other.locator('.desktop-sidebar').get_by_role('button', name='Sign out').click()
        form.wait_for()
        sees_nothing(page)
        other.locator('[name=email]').wait_for()
        sees_nothing(other)
        sign_in(other, 'bob')
        sees(page, 'bob', song)
    other.close()

    # Without that notice, coming back to the tab finds the new account or the lost rights.
    visit(page, 'return')
    sees(page, 'bob')
    now['user'] = 'ann'
    look_again(page)
    sees(page, 'ann')
    assert page.get_by_role('button', name='Scan preview').count()
    people['ann']['isAdmin'] = False
    look_again(page)
    sees(page, 'ann')
    assert not page.get_by_role('button', name='Scan preview').count()

    # Leaving network access keeps the page, so a held answer must not refill it.
    people['ann']['localAccess'] = True
    visit(page, 'local')
    sees(page, 'ann')
    hold.add('movies')
    refresh.click()
    page.wait_for_timeout(50)
    page.locator('.desktop-sidebar').get_by_role('button', name='Sign in with a password').click()
    form.wait_for()
    for route, path, user in held:
        try:
            reply(route, path, user)
        except Exception:
            pass  # The browser cancelled it, which is just as good.
    settle(page)
    assert form.count()
    sees_nothing(page)
    page.context.unroute('**/api/v1/**', mock)
