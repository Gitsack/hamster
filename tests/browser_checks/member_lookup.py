from urllib.parse import parse_qs, urlsplit

from browser_helpers import check_width

BASE = 'http://127.0.0.1:43337/?qa=lookup'
ALBUM = '0b6c4f8e-3c5a-4d3e-9a43-6c5b8d6a1f20'

def check_member_lookup(page):
    """From header search to an approved request, for titles the library does not have."""
    def fits():
        assert page.evaluate('document.documentElement.scrollWidth<=innerWidth'), page.url

    library = [dict(id='00000000-0000-0000-0000-0000000000a1', title='Paper Moons', year=2019,
                    requested=False, hasFile=True, genres=['Drama'])]
    art = 'https://image.tmdb.org/t/p/w500/'
    found = dict(
        movies=[dict(title='Paper Moons', year=2019, providerId='901', image=art + '1.jpg', overview='A travelling salesman finds a companion.'),
                dict(title='Paper Lanterns', year=2024, providerId='902', image=art + '2.jpg', overview='A lighthouse keeper writes to a city that no longer answers.'),
                dict(title='Paper Harbor', year=2022, providerId='903', image=art + '3.jpg', overview='Two sisters reopen the family boatyard.'),
                dict(title='Paper Trail', year=2021, providerId='904', image=art + '4.jpg', overview='An archivist follows a missing ledger.')],
        tvshows=[dict(title='Paper Town Tales', year=2023, providerId='911', image=art + '5.jpg'),
                 dict(title='Paper Kingdom', year=2020, providerId='912', image=art + '6.jpg')],
        albums=[dict(title='Paper Songs', creator='The Atlas', year=2001, providerId=ALBUM)],
        books=[dict(title='Paper Rivers', creator='Ann Lee', year=1998, providerId='/works/OL5W')])
    entry = lambda status, **more: dict(dict(status=status, libraryId=None, downloadId=None, files=0, total=1, request=None), **more)
    states = {'901': entry('available', libraryId=library[0]['id'], files=1),
              '904': entry('missing', request='declined'),
              '912': entry('partial', libraryId='show912', files=6, total=10)}
    writes, searches = [], []

    def mock(route):
        url = urlsplit(route.request.url)
        path, query = url.path.removeprefix('/api/v1/'), parse_qs(url.query)
        method = route.request.method
        if path == 'me':
            return route.fulfill(json=dict(id='u1', email='sam@example.test', fullName='Sam', isAdmin=False))
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=False, media=['movies', 'tv', 'music', 'books']))
        if path == 'discovery/search':
            searches.append((query['kind'][0], query['q'][0]))
            return route.fulfill(json=found[query['kind'][0]])
        if path == 'me/library/status':
            ids = query['ids'][0].split(',')
            return route.fulfill(json=dict(items={i: states[i] for i in ids if i in states}, defaults=None))
        if path.startswith(('watchlist/', 'me/requests/')) and method == 'PUT':
            writes.append((path, route.request.post_data_json))
            external = path.split('/', 3 if path.startswith('me') else 2)[-1].replace('%2F', '/')
            if path.startswith('me/requests/'):
                known = states.get(external) or entry('requested')
                states[external] = dict(known, request='pending')
            return route.fulfill(status=204)
        if path == 'movies':
            return route.fulfill(json=library)
        if path in ('tvshows', 'albums', 'artists', 'authors', 'books'):
            return route.fulfill(json=[])
        if path == 'finder':
            return route.fulfill(json=[dict(section='movies', id=library[0]['id'], title='Paper Moons', note='2019',
                                            hasFile=True, partial=False, requested=False)])
        if path == 'watch-providers/batch':
            return route.fulfill(json=dict(providers={}))
        if path == 'watch-providers/links':
            return route.fulfill(json=dict(links=[]))
        if path.startswith('for-you/extras/'):
            return route.fulfill(json=dict(key=None, cast=[], runtime=104, genres=['Drama']))
        if path == 'for-you':
            return route.fulfill(json=dict(cards=[]))
        if path.startswith('recommendations/'):
            return route.fulfill(json=dict(lanes=[]))
        if path.endswith('/discover'):
            return route.fulfill(json=dict(page=1, totalPages=1, results=[
                dict(tmdbId=920 + n, title=t, year=2024, posterUrl=art + str(n + 1) + '.jpg')
                for n, t in enumerate(('Glass Orchard', 'Night Ferry'))]))
        if path.startswith('artwork'):
            return route.fulfill(body='<svg xmlns="http://www.w3.org/2000/svg"/>', content_type='image/svg+xml')
        return route.fallback()

    page.route('**/api/v1/**', mock)
    row = lambda title: page.locator('.discover-result').filter(has=page.get_by_text(title, exact=True))
    try:
        for name, size in (('desktop', dict(width=1280, height=900)), ('phone', dict(width=390, height=844))):
            writes.clear()
            for key in ('902', '903', '911', ALBUM, '/works/OL5W', '920', '921'):
                states.pop(key, None)
            page.set_viewport_size(size)
            page.goto(BASE + name + '#/tools/overview')
            # Header search shows the owned copy and leads beyond the library.
            page.get_by_role('button', name='Search Hamster').first.click()
            box = page.get_by_role('combobox', name='Search Hamster')
            box.fill('paper')
            page.get_by_role('option', name='Paper Moons Movie · 2019 Available').wait_for()
            page.get_by_role('option', name='Movie search · paper Find and request').click()
            row('Paper Lanterns').wait_for()
            assert page.get_by_label('Search titles').input_value() == 'paper'
            assert page.locator('.library-search > a').filter(has_text='Paper Moons').locator('.availability').inner_text() == 'Available'
            # What is here, refused or free to request reads from the row itself.
            assert row('Paper Moons').locator('.library-status').inner_text() == 'In library'
            assert row('Paper Moons').get_by_role('link', name='Open Paper Moons', exact=True).is_visible()
            assert not row('Paper Moons').get_by_role('button', name='Request').count()
            assert row('Paper Trail').locator('.library-status').inner_text() == 'Declined'
            assert row('Paper Trail').get_by_role('link', name='View your request for Paper Trail').get_attribute('href') == '#/requests'
            ask = row('Paper Lanterns').get_by_role('button', name='Request Paper Lanterns', exact=True)
            assert ask.inner_text() == 'Request'
            assert ask.evaluate('el => el.getBoundingClientRect().height') >= 36
            fits()
            ask.click()
            row('Paper Lanterns').get_by_text('Awaiting approval', exact=True).wait_for()
            page.get_by_role('status').filter(has_text='Paper Lanterns requested. An administrator will review it.').wait_for()
            assert not row('Paper Lanterns').get_by_role('button', name='Request').count()
            assert [p for p, _ in writes] == ['watchlist/movie/902', 'me/requests/movie/902'], writes
            # The confirmation never covers the state it confirms.
            over, state = page.locator('.request-notice').bounding_box(), row('Paper Lanterns').locator('.discover-state').bounding_box()
            assert over['y'] >= state['y'] + state['height'] or over['y'] + over['height'] <= state['y'], (over, state)
            fits()
            page.get_by_role('button', name='Dismiss notice').click()
            # The same action and confirmation inside the details.
            row('Paper Harbor').locator('.discover-open').click()
            sheet = page.locator('dialog[open]')
            sheet.get_by_role('button', name='Request Paper Harbor', exact=True).wait_for()
            for hidden in ('Download options', 'Add to library'):
                assert not sheet.get_by_role('button', name=hidden).count(), hidden
            page.wait_for_function("!document.querySelector('dialog[open] .status-action').disabled")
            # A named button at every width, not an icon.
            assert sheet.locator('.status-action').evaluate('el => el.offsetWidth') > 80
            sheet.get_by_role('button', name='Request Paper Harbor', exact=True).click()
            sheet.get_by_text('An administrator will review it.', exact=False).wait_for()
            sheet.locator('.feature-status').get_by_text('Awaiting approval', exact=True).wait_for()
            assert not sheet.get_by_role('button', name='Request Paper Harbor').count()
            check_width(page)
            page.keyboard.press('Escape')
            # Switching type keeps the words. A show with gaps can still be completed.
            look = page.get_by_role('navigation', name='Look for')
            look.get_by_role('link', name='TV shows').click()
            assert row('Paper Kingdom').locator('.library-status').inner_text() == 'Partially available · 6/10'
            row('Paper Kingdom').get_by_role('button', name='Request Paper Kingdom').click()
            row('Paper Kingdom').get_by_text('Awaiting approval', exact=True).wait_for()
            assert writes[-1] == ('me/requests/tv/912', dict(season=-1)), writes[-1]
            assert row('Paper Kingdom').get_by_text('Partially available · 6/10').is_visible()
            for part in page.locator('.discover-state > *').all():
                edge = part.bounding_box()
                assert edge['x'] >= 0 and edge['x'] + edge['width'] <= size['width'], edge
            states['912'] = dict(states['912'], request=None)
            for link, title, path in (('Albums', 'Paper Songs', 'me/requests/album/' + ALBUM),
                                      ('Books', 'Paper Rivers', 'me/requests/book/%2Fworks%2FOL5W')):
                look.get_by_role('link', name=link).click()
                row(title).get_by_role('button', name='Request ' + title).click()
                row(title).get_by_text('Awaiting approval', exact=True).wait_for()
                assert writes[-1] == (path, {}), writes[-1]
                fits()
            # Typing never asks a provider. The next search does.
            count = len(searches)
            page.get_by_label('Search titles').fill('paper boats')
            page.get_by_text('Find “paper boats” and request it.', exact=False).wait_for()
            assert len(searches) == count
            page.get_by_label('Search titles').press('Enter')
            row('Paper Rivers').wait_for()
            assert searches[-1] == ('books', 'paper boats')
            # Explore details carry the same Request button.
            page.goto(BASE + name + '#/tools/discover/movies')
            page.get_by_role('button', name='Glass Orchard · 2024', exact=True).first.click()
            sheet.get_by_role('button', name='Request Glass Orchard', exact=True).click()
            sheet.locator('.feature-status').get_by_text('Awaiting approval', exact=True).wait_for()
            check_width(page)
            page.keyboard.press('Escape')
    finally:
        page.unroute('**/api/v1/**', mock)
