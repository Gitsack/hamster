ENTRY = '00000000-0000-0000-0000-0000000000d1'

def check_imdb_entry(page):
    """A match that only shares title and year with the entry of an IMDb list waits for an answer. Nothing
    selects it but its own checkbox, and two files for such an entry say the same."""
    def title(id, name, year):
        hit = dict(title=name, year=year, providerId=id)
        return dict(id=id, section='movies', name=name, year=year, state='clear', reason=None, error=None,
                    options=[hit], choice=hit, libraryId=ENTRY, guide=[])

    def file(id, owner, path, reason):
        return dict(id=id, titleId=owner, path=path, size=1600000000, season=None, episodes=[], episodeTitle=None, fixed=False,
                    state='choice', reason=reason, detail=None, target='movies/' + owner, selectable=True, selected=False)

    titles = [title('1', 'Paper Comet', 2018), title('2', 'Velvet Anchor', 2015)]
    files = {row['id']: row for row in [
        file('a', '1', 'Paper Comet (2018)/' + 'Paper.Comet.' * 9 + '2018.mkv', 'imdb_entry'),
        file('b', '2', 'Velvet Anchor (2015)/1080p.mkv', 'imdb_duplicate'),
        file('c', '2', 'Velvet Anchor (2015)/720p.mkv', 'imdb_duplicate')]}
    sent = []

    def mock(route):
        path, body = route.request.url.split('/api/v1/')[1], None
        if route.request.method in ('POST', 'PATCH'):
            body = route.request.post_data_json
        if path == 'imports/folders/c1/files':
            sent.append(body)
            for id in body['ids']:
                files[id]['selected'] = body['selected']
        n = sum(f['selected'] for f in files.values())
        totals = dict(files=3, selected=n, movies=n, episodes=0, newMovies=0, newShows=0, filled=n, requested=n, downloading=0,
                      upgrades=0, open=2 - n)
        state = dict(titles=titles, files=list(files.values()), totals=totals, revision=str(len(sent)))
        if path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['movies', 'tv'])
        elif path == 'imports/folders':
            data = dict(id='c1') if body else dict(roots=[dict(id='r', name='Old collection', path='/media/old', media='movies')], checks=[], lookup=True)
        elif path == 'imports/folders/c1':
            data = dict(state, id='c1', root='Old collection', path='/media/old', phase='review', registered=4, skipped=0, partial=False,
                        error=None, interrupted=False, offline=False, undoneAt=None, lookup=True, unproven=False,
                        progress=dict(files=3, titles=2, lookedUp=2, queued=0, done=0, added=0, failed=0))
        elif path == 'imports/folders/c1/files':
            data = state
        else:
            return route.fallback()
        route.fulfill(json=data)

    page.route('**/api/v1/**', mock)
    try:
        page.goto('http://127.0.0.1:43337/?qa=imdb-entry#/tools/imports/library')
        page.get_by_role('button', name='Add a folder', exact=True).click()
        page.get_by_role('button', name='Check folder').click()
        page.get_by_role('heading', name='Review Old collection').wait_for()
        ask = lambda name: page.get_by_role('article', name=name, exact=True)
        one, two = ask('Paper Comet (2018)'), ask('Velvet Anchor (2015)')
        for question in (one, two):
            question.get_by_text('it could be a different film').wait_for()
            assert question.get_by_role('link', name='Open the movie in your library').get_attribute('href') == '#/movies/' + ENTRY
        two.get_by_text('More than one file for this movie.').wait_for()
        for width, scheme in ((320, 'dark'), (390, 'light'), (1280, 'dark')):
            page.set_viewport_size(dict(width=width, height=844))
            page.emulate_media(color_scheme=scheme)
            assert page.locator('.ws-body').evaluate('el => el.scrollWidth <= el.clientWidth + 1'), width
            assert page.evaluate('document.body.scrollWidth <= innerWidth'), width
        add = page.get_by_role('button', name='Review and add')
        assert add.is_disabled() and not page.get_by_role('button', name='Select all').count()
        box = one.get_by_role('checkbox', name='Add as Paper Comet (2018)')
        assert not box.is_checked()
        box.focus()
        page.keyboard.press('Space')
        page.locator('.intake-bar').get_by_text('1 file to add').wait_for()
        assert box.is_checked()
        two.get_by_role('button', name='1080p').click()
        page.locator('.intake-bar').get_by_text('2 files to add').wait_for()
        assert sent == [dict(ids=['a'], selected=True), dict(ids=['b'], selected=True)], sent
        # Going back on it is as easy.
        box.click()
        page.locator('.intake-bar').get_by_text('1 file to add').wait_for()
    finally:
        page.unroute('**/api/v1/**', mock)
