from urllib.parse import urlsplit

ROOT = 'http://127.0.0.1:43337/'
API = ROOT + 'api/v1/'
# Each mocked refusal below is answered once.
EXPECTED_ERRORS = [(API + 'movies', 403), (API + 'movies', 500), (API + 'albums', 503)]
CONNECTION = ('not answering', 'server is running', 'Failed to fetch')

def check_library_failure(page):
    """A library that did not load says why, keeps search and filters, and recovers from Retry."""
    ids = [f'00000000-0000-4000-8000-00000000f{n:03}' for n in range(6)]
    titles = [dict(id=key, title=f'Title {n}', name=f'Title {n}', year=1990 + n * 4, requested=False,
                   genres=['Drama' if n % 2 else 'Comedy'], hasFile=n < 4, trackCount=2, fileCount=2)
              for n, key in enumerate(ids)]
    songs = [dict(id=key, title=f'Song {n}', artist='Daybreak', album=None, duration=60) for n, key in enumerate(ids)]
    answers = {'movies': titles, 'albums': titles, 'tracks/files': songs}
    # 'down' drops the connection, a number is refused with that status, None answers.
    mode = dict(now=None)
    held = []
    hold = [False]

    def answer(route):
        if mode['now'] == 'down':
            return route.abort('connectionrefused')
        if mode['now']:
            # Empty like the server's own 403, so nothing but the status can explain it.
            return route.fulfill(status=mode['now'], body='')
        route.fulfill(json=answers[urlsplit(route.request.url).path.removeprefix('/api/v1/')])
    def library(route):
        held.append(route) if hold[0] else answer(route)
    def release():
        hold[0] = False
        while held:
            answer(held.pop(0))
    for path in ('movies', 'albums', 'tracks/files?*'):
        page.route('**/api/v1/' + path, library)

    failure = page.locator('.load-failure')
    alert = failure.get_by_role('alert')
    retry = failure.get_by_role('button')
    cards = page.locator('.movie')
    heading = page.locator('main h1')
    def visit(name, route='movies'):
        page.goto(f'{ROOT}?qa=failure-{name}#/{route}')
    def says(*parts, never=()):
        alert.wait_for()
        text = failure.inner_text()
        assert all(part in text for part in parts) and not any(part in text for part in never), text
        assert 'Failed to fetch' not in page.locator('body').inner_text()
    def focused(locator):
        return locator.evaluate('el => el === document.activeElement')
    def tab_to(locator):
        for _ in range(60):
            page.keyboard.press('Tab')
            if focused(locator):
                return
        raise AssertionError('Tab never reaches it')

    # Nothing loaded yet: the page names the problem in place of the titles, on every width.
    for scheme in ('light', 'dark'):
        page.emulate_media(color_scheme=scheme)
        for width in (320, 390, 1280):
            page.set_viewport_size(dict(width=width, height=787))
            mode['now'] = 'down'
            visit(f'{scheme}-{width}')
            says('Couldn’t load movies', 'Hamster is not answering', never=('No movies yet', 'permission'))
            assert heading.inner_text() == 'Movies' and page.get_by_role('alert').count() == 1
            assert not page.get_by_text('Loading library').count() and not page.locator('.empty').count()
            assert page.evaluate('document.body.scrollWidth <= innerWidth'), width
            box = retry.bounding_box()
            assert box['height'] >= (44 if width < 640 else 36), box
            assert box['y'] + box['height'] <= page.locator('.tab-bar').bounding_box()['y'] if width < 640 else True

    # Keyboard: Tab reaches Retry, which keeps focus while it runs and after failing again.
    page.set_viewport_size(dict(width=390, height=787))
    tab_to(retry)
    assert retry.evaluate("el => el.matches(':focus-visible') && getComputedStyle(el).outlineStyle !== 'none'")
    hold[0] = True
    page.keyboard.press('Enter')
    failure.get_by_role('button', name='Retrying…').wait_for()
    page.wait_for_timeout(50)
    page.keyboard.press('Enter')
    assert focused(retry) and len(held) == 1, held
    release()
    failure.get_by_role('button', name='Retry', exact=True).wait_for()
    says('Couldn’t load movies')
    assert focused(retry)
    mode['now'] = None
    page.keyboard.press('Enter')
    cards.first.wait_for()
    assert not failure.count() and cards.count() == len(titles)
    # The button is gone, so the keyboard goes on from the heading.
    assert focused(heading)

    # A failed refresh keeps the titles, the search, the filters and the chosen tab.
    page.get_by_role('button', name='Filters', exact=True).click()
    page.get_by_label('Genre', exact=True).select_option('Comedy')
    page.get_by_label('Decade', exact=True).select_option('1990')
    tab = page.get_by_role('group', name='Filter library').get_by_role('button', name='Available')
    tab.click()
    search = page.get_by_role('searchbox')
    search.fill('title')
    page.get_by_role('button', name='Filters (2)', exact=True).wait_for()
    shown = cards.count()
    assert 0 < shown < len(titles)
    def kept():
        assert search.input_value() == 'title' and tab.get_attribute('aria-pressed') == 'true'
        page.get_by_role('button', name='Filters (2)', exact=True).wait_for()
        assert cards.count() == shown
    mode['now'] = 'down'
    for width in (320, 390, 1280):
        page.set_viewport_size(dict(width=width, height=787))
        page.get_by_role('button', name='Refresh library').click()
        says('Couldn’t refresh movies', 'what loaded earlier', 'Hamster is not answering')
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), width
        page.set_viewport_size(dict(width=390, height=787))
        kept()
    mode['now'] = None
    retry.focus()
    page.keyboard.press('Enter')
    failure.wait_for(state='detached')
    kept()
    assert focused(heading)

    # Saved filters and the typed search also survive leaving for a library that fails.
    mode['now'] = 503
    page.locator('.library-toolbar').get_by_role('link', name='Music', exact=True).click()
    says('Couldn’t load albums', 'not ready (error 503)', never=CONNECTION)
    mode['now'] = None
    page.locator('.library-toolbar').get_by_role('link', name='Movies', exact=True).click()
    cards.first.wait_for()
    kept()
    page.evaluate("localStorage.removeItem('library.view.movies')")

    # A refusal is about access and a server error about the server, never about the network.
    page.set_viewport_size(dict(width=1280, height=845))
    mode['now'] = 403
    visit('forbidden')
    says('Couldn’t load movies', 'do not have permission', never=CONNECTION + ('No movies yet',))
    mode['now'] = 500
    retry.click()
    failure.get_by_text('error 500').wait_for()
    says('Couldn’t load movies', never=CONNECTION + ('permission',))
    mode['now'] = None
    retry.click()
    cards.first.wait_for()

    # Empty is an answer. It is not a failure, and a failure is not empty.
    answers['movies'] = []
    visit('empty')
    page.get_by_role('heading', name='No movies yet').wait_for()
    assert not failure.count() and not page.get_by_role('alert').count()
    mode['now'] = 'down'
    page.get_by_role('button', name='Refresh library').click()
    says('Couldn’t load movies', never=('No movies yet', 'loaded earlier'))
    mode['now'] = None
    retry.click()
    page.get_by_role('heading', name='No movies yet').wait_for()
    answers['movies'] = titles

    # A device that goes offline is told so instead of waiting, and recovers by itself.
    page.context.set_offline(True)
    mode['now'] = 'down'
    page.get_by_role('button', name='Refresh library').click()
    says('Couldn’t load movies', 'Hamster is not answering')
    mode['now'] = None
    page.context.set_offline(False)
    cards.first.wait_for()
    assert not failure.count()

    # Tracks load on their own and behave the same, with the search in place.
    page.set_viewport_size(dict(width=390, height=787))
    visit('tracks', 'tools/tracks')
    page.get_by_text('Song 0', exact=True).wait_for()
    mode['now'] = 'down'
    search.fill('song')
    says('Couldn’t load tracks', 'Hamster is not answering', never=('No matching tracks', 'No tracks yet'))
    assert search.input_value() == 'song'
    mode['now'] = None
    tab_to(retry)
    page.keyboard.press('Enter')
    page.get_by_text('Song 0', exact=True).wait_for()
    assert not failure.count() and search.input_value() == 'song' and focused(heading)
