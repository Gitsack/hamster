from urllib.parse import parse_qs, urlsplit

from browser_helpers import check_width

ROOT = '00000000-0000-0000-0000-0000000000f1'
MOVIE, SHOW = ('00000000-0000-0000-0000-0000000000%s' % n for n in ('a1', 'a2'))

def check_add_leftover(page):
    """Adding a title in Discover or requesting it on its page makes it wanted. If an undo left its
    file behind, that asks first. Everything else about a title goes through without a question."""
    def found(state, *paths, count=None):
        return dict(state=state, count=count or len(paths), paths=paths, folders=[dict(id=ROOT, name='Old collection')])
    seen = found('present', 'Brass Weather (2009)/Brass.Weather.2009.mkv')
    choir = found('present', 'Granite Choir (2008)/Granite Choir S01E01.mkv')
    left = {'409': [found('unknown', *seen['paths']), seen], '7': [choir]}
    asked, writes, checks = [], [], []
    movie = dict(id=MOVIE, title='Copperline', year=2021, tmdbId='410', requested=False, monitored=False, hasFile=False)
    episodes = [dict(id='e%d' % n, title='Verse %d' % n, seasonNumber=1, episodeNumber=n, hasFile=False, requested=False,
                     airDate='2008-02-0%d' % n) for n in (1, 2)]
    show = dict(id=SHOW, title='Granite Choir', year=2008, tmdbId='7', requested=False, monitored=False,
                seasons=[dict(seasonNumber=1, episodes=episodes)])
    hits = dict(movies=[dict(title='Brass Weather', year=2009, providerId='409'), dict(title='Harbor Lights', year=2024, providerId='411')],
                tvshows=[dict(title='Granite Choir', year=2008, providerId='7')])
    def mock(route):
        url, method = urlsplit(route.request.url), route.request.method
        path, query = url.path.removeprefix('/api/v1/'), {k: v[0] for k, v in parse_qs(url.query).items()}
        if path == 'imports/leftover':
            asked.append(query)
            states = left.get(query.get('id'), [])
            if query.get('episode') == '2': states = []
            return route.fulfill(json=dict(leftover=(states.pop(0) if len(states) > 1 else states[0]) if states else None))
        if path == 'imports/folders':
            if method == 'POST': checks.append(1)
            return route.fulfill(json=dict(roots=[dict(id=ROOT, name='Old collection', path='/media/old', media=None)], checks=[], lookup=True))
        if method in ('POST', 'PUT') and (path == 'discovery' or path.startswith(('movies/', 'tvshows/'))):
            writes.append((path, route.request.post_data_json))
            return route.fulfill(status=201 if path == 'discovery' else 200, json=dict(id=MOVIE))
        reply = {'capabilities': dict(writable=True, jobs=True, media=['movies', 'tv']),
                 'me/library/status': dict(items={}, defaults=dict(rootFolderId=ROOT, qualityProfileId=None)),
                 'discovery/search': hits.get(query.get('kind'), []),
                 'movies': [movie], 'movies/' + MOVIE: movie, 'tvshows': [show], 'tvshows/' + SHOW: show,
                 'rootfolders': [dict(id=ROOT, name='Old collection', mediaType=None)], 'qualityprofiles': [], 'qualityprofiles/defaults': {},
                 'me/library/movies/' + MOVIE: dict(mediaType='movie', externalId='410', saved=False, requested=False),
                 }.get(path, dict(results=[]) if path.endswith('/similar') else None)
        return route.fulfill(json=reply) if reply is not None and method == 'GET' else route.fallback()
    def search(kind):
        page.goto('http://127.0.0.1:43337/?qa=%s#/tools/discover/%s' % (kind, kind))
        page.get_by_label('Search catalog').fill('any')
        page.get_by_label('Search catalog').press('Enter')
        page.locator('.discover-result').first.wait_for()
    def fits(sheet):
        for width, scheme in ((320, 'dark'), (390, 'light'), (1280, 'dark')):
            page.set_viewport_size(dict(width=width, height=844))
            page.emulate_media(color_scheme=scheme)
            check_width(page)
            assert sheet.evaluate('el => el.scrollWidth <= el.clientWidth + 1'), width
    button = lambda name: page.get_by_role('button', name=name, exact=True)
    present = page.get_by_role('dialog', name='Already in your folder')
    page.route('**/api/v1/**', mock)
    try:
        # An ordinary title is added with one click.
        search('movies')
        button('Add Harbor Lights').click()
        page.get_by_role('status').filter(has_text='Harbor Lights added.').wait_for()
        assert [w[1]['providerId'] for w in writes] == ['411'] and not page.locator('dialog[open]').count()

        button('Add Brass Weather').click()
        sheet = page.get_by_role('dialog', name='Folder could not be checked')
        sheet.get_by_text('Adding it here marks the title as wanted').wait_for()
        fits(sheet)
        # Seen after all: asks again instead of adding. Closing adds nothing.
        sheet.get_by_role('button', name='Add anyway').click()
        present.get_by_text('Hamster just found a file of Brass Weather.').wait_for()
        fits(present)
        page.keyboard.press('Escape')
        present.wait_for(state='detached')
        button('Add Brass Weather').wait_for()
        assert len(writes) == 1 and not page.get_by_role('alert').count()

        # The dialog with library options asks as well, and an informed choice goes through once.
        page.locator('.discover-open').first.click()
        button('Add to library').click()
        page.locator('.discover-add button.primary').click()
        present.get_by_role('button', name='Add anyway').click()
        page.get_by_role('status').filter(has_text='Brass Weather added.').wait_for()
        assert [w[1]['providerId'] for w in writes] == ['411', '409']

        # A movie that is typed in is looked for by title and year.
        button('Add manually').click()
        form = page.locator('.discover-add')
        form.locator('[name=title]').fill('Tin Harbor')
        form.locator('[name=year]').fill('1999')
        form.locator('button.primary').click()
        page.get_by_role('status').filter(has_text='Tin Harbor added.').wait_for()
        assert asked[-1] == dict(kind='movie', title='Tin Harbor', year='1999')

        # A show, and the way to its file. Nothing starts by itself.
        search('tvshows')
        button('Add Granite Choir').click()
        present.get_by_text('request those on the page of the show').wait_for()
        assert asked[-1] == dict(kind='tv', id='7')
        fits(present)
        present.get_by_role('button', name='Check Old collection').click()
        button('Check folder').wait_for()
        assert page.get_by_label('Library folder').input_value() == ROOT
        assert len(writes) == 3 and not checks

        # On the page of a show only what is requested counts.
        page.goto('http://127.0.0.1:43337/?qa=show#/tvshows/' + SHOW)
        button('Request S01E02').click()
        page.get_by_text('Episode requested.', exact=True).wait_for()
        assert asked[-1] == dict(kind='tv', id='7', seasons='1', episode='2') and len(writes) == 4
        button('Request S01E01').click()
        present.get_by_text('Requesting marks this as wanted').wait_for()
        fits(present)
        page.keyboard.press('Escape')
        present.wait_for(state='detached')
        button('Request season').click()
        present.wait_for()
        assert asked[-1] == dict(kind='tv', id='7', seasons='1') and len(writes) == 4
        present.get_by_role('button', name='Request anyway').click()
        page.get_by_text('Season 1 requested.', exact=True).wait_for()
        assert writes[-1] == ('tvshows/' + SHOW + '/season/1/request', dict(requested=True))

        # Following a movie downloads nothing. Requesting it does.
        left['410'] = [found('changed', 'Copperline (2021)/Copperline.mkv')]
        page.goto('http://127.0.0.1:43337/?qa=movie#/movies/' + MOVIE)
        count = len(asked)
        button('More actions').click()
        button('Follow').click()
        button('Request for library').click()
        sheet = page.get_by_role('dialog', name='Maybe still in your folder')
        sheet.wait_for()
        assert len(asked) == count + 1 and writes[-1] == ('movies/' + MOVIE, dict(monitored=True))
        fits(sheet)
        sheet.get_by_role('button', name='Request anyway').click()
        sheet.wait_for(state='detached')
        page.wait_for_timeout(200)
        assert writes[-1] == ('movies/' + MOVIE, dict(requested=True))
    finally:
        page.unroute('**/api/v1/**', mock)
