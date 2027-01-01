import re

URL = 'http://127.0.0.1:43337/'
ROOT = dict(id='r', name='Film shelf', path='/media/films', media='movies')


def folder(films):
    """A review during an outage: every film may be one that a list added under another title."""
    listed = [dict(id='l%d' % n, title=name, year=2018, requested=n != 2, downloading=n == 1, elsewhere='Archive' if n == 3 else None)
              for n, name in enumerate(('Papierkomet', 'Tin Harbor', 'Glass Tide', 'North Lamp'))]
    titles, files = {}, {}
    for n in range(films):
        name = 'Paper Comet' if not n else 'Quiet Reel %03d' % n
        titles['t%d' % n] = dict(
            id='t%d' % n, section='movies', name=name, year=2018, state='clear', reason=None, error=None, options=[],
            choice=dict(title=name, year=2018, providerId=str(n)), libraryId=None, libraryTitle=None, near=4, lookAgain=True, guide=[])
        for part in ('1080p', '480p') if not n else ('1080p',):
            id = 'f%d-%s' % (n, part)
            files[id] = dict(
                id=id, titleId='t%d' % n, path='%s (2018)/%s.2018.%s.mkv' % (name, name.replace(' ', '.'), part), size=1600000000,
                season=None, episodes=[], episodeTitle=None, fixed=False, state='choice', detail=None, target='movies/%d' % n,
                reason='maybe_listed' if n else 'maybe_listed_duplicate', selectable=True, selected=False)
    titles['sure'] = dict(titles['t0'], id='sure', name='Old Lantern', year=1990, near=0, lookAgain=False,
                          choice=dict(title='Old Lantern', year=1990, providerId='x'))
    files['sure'] = dict(files['f0-480p'], id='sure', titleId='sure', path='Old Lantern (1990).mkv', target='movies/x', reason=None,
                         state='ready', selected=True)
    return dict(titles=titles, files=files, listed=listed, phase='review', away=True, sent=[])


def serve(page, data):
    """Answers like the server. Returns the route handler."""
    titles, files = data['titles'], data['files']

    def state():
        chosen = [f for f in files.values() if f['selected']]
        near = any(t['near'] for t in titles.values())
        open = {f['target'] for f in files.values()} - {f['target'] for f in chosen}
        totals = dict(files=len(files), selected=len(chosen), movies=len(chosen), episodes=0, newMovies=len(chosen), newShows=0,
                      filled=0, requested=0, downloading=0, upgrades=0, open=len(open))
        return dict(titles=list(titles.values()), files=list(files.values()), totals=totals, listed=data['listed'] if near or not titles['t0']['near'] and titles['t0']['libraryId'] else [],
                    revision=str(len(data['sent'])))

    def settle(id, entry=None):
        titles[id].update(near=0, lookAgain=False, libraryId=entry and entry['id'], libraryTitle=entry and entry['title'])
        own = [f for f in files.values() if f['titleId'] == id]
        for f in own:
            f.update(reason='duplicate' if len(own) > 1 else None, state='choice' if len(own) > 1 else 'ready', selected=len(own) == 1)

    def mock(route):
        request = route.request
        path = request.url.split('/api/v1/')[1]
        body = request.post_data_json if request.method in ('POST', 'PATCH') else None
        if body is not None and path.startswith('imports/'):
            data['sent'].append((path, body))
        if path == 'capabilities':
            answer = dict(writable=True, jobs=True, media=['movies', 'tv', 'music', 'books'])
        elif path == 'imports/folders':
            answer = dict(id='c1') if body else dict(roots=[ROOT], checks=[], lookup=True)
        elif path == 'imports/folders/c1':
            answer = dict(state(), id='c1', root=ROOT['name'], path=ROOT['path'], phase='review', registered=4, skipped=0,
                          partial=False, error=None, interrupted=False, offline=False, undoneAt=None, lookup=True, unproven=False)
        elif path == 'imports/folders/c1/continue':
            if not data['away']:
                for id, title in titles.items():
                    if title['near']:
                        settle(id, data['listed'][0] if id == 't0' else None)
            answer = dict(id='c1')
        elif path.startswith('imports/folders/c1/titles/'):
            id = path.rsplit('/', 1)[1]
            if data.get('hold'):
                data['held'].append(route)
                return
            if body.get('sameAs'):
                settle(id, next(row for row in data['listed'] if row['id'] == body['sameAs']))
                titles[id]['choice']['sameAs'] = body['sameAs']
                titles[id]['state'] = 'chosen'
                if next(row for row in data['listed'] if row['id'] == body['sameAs']).get('hasFile'):
                    for f in [f for f in files.values() if f['titleId'] == id]:
                        f.update(state='out', reason='has_file', detail='Papierkomet (2018)/Papierkomet.mkv', selected=False, selectable=False)
            else:
                titles[id]['choice'].pop('sameAs', None)
                titles[id].update(near=4, lookAgain=True, libraryId=None, libraryTitle=None, state='clear')
                own = [f for f in files.values() if f['titleId'] == id]
                for f in own:
                    f.update(state='choice', selected=False, selectable=True, detail=None, reason='maybe_listed' + ('_duplicate' if len(own) > 1 else ''))
            answer = state()
        elif path == 'imports/folders/c1/files':
            for id in body['ids']:
                files[id]['selected'] = body['selected']
            answer = state()
        else:
            return route.fallback()
        route.fulfill(json=answer)

    page.route('**/api/v1/**', mock)
    return mock


def open_review(page, name):
    page.goto(URL + '?qa=' + name + '#/tools/imports/library')
    page.get_by_role('button', name='Add a folder', exact=True).click()
    page.get_by_role('button', name='Check folder').click()
    page.get_by_role('heading', name='Review Film shelf').wait_for()


def check_maybe_listed(page):
    """Films that a list may have added under another title: one action for many, by hand for a few."""
    def fits():
        for width, scheme in ((320, 'dark'), (390, 'light'), (1280, 'dark')):
            page.set_viewport_size(dict(width=width, height=844))
            page.emulate_media(color_scheme=scheme)
            assert page.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1'), width
            assert page.evaluate('document.body.scrollWidth <= innerWidth'), width
            for button in page.locator('.intake-doubt .import-buttons button, .intake-near button').all()[:8]:
                assert button.bounding_box()['height'] >= 36, (width, button.inner_text())

    data = folder(150)
    sent = data['sent']
    mock = serve(page, data)
    try:
        # Many: one notice above a closed list. Nothing is selected and nothing has to be answered.
        page.set_viewport_size(dict(width=390, height=844))
        open_review(page, 'maybe-many')
        notice = page.get_by_role('region', name='150 movies may already be in your library')
        notice.wait_for()
        again = page.get_by_role('button', name='Check again')
        assert again.count() == 1
        box = again.bounding_box()
        assert box['y'] + box['height'] < 844, 'Check again is below the first screen of a phone'
        notice.get_by_text('Requests stay open and can still download.').wait_for()
        group = page.get_by_role('button', name='Maybe already in your library')
        assert group.get_attribute('aria-expanded') == 'false'
        assert not page.get_by_role('article').count()
        page.locator('.intake-bar').get_by_text('1 file to add').wait_for()
        fits()
        notice.get_by_role('button', name='Show requested movies').click()
        assert notice.get_by_role('link').all_inner_texts() == ['Papierkomet (2018)', 'Tin Harbor (2018)', 'North Lamp (2018)']
        fits()

        # TMDB is still away: it says so and keeps everything.
        again.focus()
        page.keyboard.press('Enter')
        notice.get_by_text('Checked again. TMDB still did not answer for 150 titles.').wait_for()
        assert sent[-1][0].endswith('/continue')

        # By hand: a new film, taken back, and the film of the list with both of its files.
        notice.get_by_role('button', name='Match by hand').focus()
        page.keyboard.press('Enter')
        assert group.get_attribute('aria-expanded') == 'true'
        page.wait_for_function("document.activeElement.id === 'intake-maybe'")
        fits()
        ask = lambda name: page.get_by_role('article', name=name, exact=True)
        reel = ask('Quiet Reel 001 (2018)')
        assert not reel.locator('[aria-pressed=true]').count()
        assert reel.get_by_role('button', name=re.compile('^Yes, it is North Lamp')).is_disabled()
        other = reel.get_by_role('button', name=re.compile('^No, it is another film'))
        other.click()
        page.get_by_role('region', name='149 movies may already').wait_for()
        assert sent[-1][1] == dict(ids=['f1-1080p'], selected=True)
        other.click()
        page.get_by_role('region', name='150 movies may already').wait_for()
        assert sent[-1][1] == dict(unsure=True)
        comet = ask('Paper Comet (2018)')
        assert comet.get_by_role('button', name=re.compile('^No, it is another film')).count() == 2
        comet.get_by_role('button', name=re.compile('^Yes, it is Papierkomet')).click()
        assert sent[-1] == ('imports/folders/c1/titles/t0', dict(sameAs='l0'))
        comet.get_by_text('You said that this is Papierkomet in your library.').wait_for()
        comet.get_by_text('More than one file for this movie. Choose one.').wait_for()
        comet.get_by_role('button', name='1080p').click()
        page.locator('.intake-bar').get_by_text('2 files to add').wait_for()

        # The confirmation repeats what can still be downloaded.
        page.get_by_role('button', name='Review and add').click()
        page.get_by_role('dialog').get_by_text('149 movies left out may already be requested').wait_for()
        page.keyboard.press('Escape')

        # TMDB is back: one press settles the rest.
        data['away'] = False
        again.click()
        page.locator('.intake-doubt').wait_for(state='detached')
        page.locator('.intake-bar').get_by_text('151 files to add').wait_for()
        assert not [path for path, _ in sent if path.endswith('/add')]
    finally:
        page.unroute('**/api/v1/**', mock)

    # TMDB contradicts an answer for one of two files: it says so, selects nothing, and shows both ways out.
    data = folder(1)
    data['titles']['t0'].update(near=0, lookAgain=False, libraryId='l0', libraryTitle='Papierkomet')
    data['titles']['t9'] = dict(data['titles']['t0'], id='t9', name='Komet', conflict='Tin Harbor')
    data['files']['f0-1080p'].update(reason='duplicate')
    data['files']['f0-480p'].update(reason='conflict_duplicate', titleId='t9')
    mock = serve(page, data)
    try:
        open_review(page, 'maybe-conflict')
        ask = page.get_by_role('article', name='Paper Comet (2018)', exact=True)
        ask.get_by_text('TMDB contradicts your answer.').wait_for()
        ask.get_by_text('Your answer is not used. Nothing was added, and no request changed.').wait_for()
        assert 'is Tin Harbor' in ask.inner_text() and 'Papierkomet in your library' in ask.inner_text()
        assert not ask.locator('[aria-pressed=true]').count()
        fits()
        ask.get_by_role('button', name='Choose another movie').focus()
        page.keyboard.press('Enter')
        ask.get_by_role('searchbox').wait_for()
        fits()
        ask.get_by_role('button', name='Choose another movie').click()
        ask.get_by_role('button', name='480p').click()
        assert data['sent'][-1][1] == dict(ids=['f0-480p'], selected=True)
        page.locator('.intake-bar').get_by_text('2 files to add').wait_for()
    finally:
        page.unroute('**/api/v1/**', mock)

    # The movie has its file by now: Yes leaves the new files out and says why, and can be taken back.
    data = folder(1)
    data['listed'][0].update(hasFile=True, requested=False, elsewhere='Archive')
    mock = serve(page, data)
    try:
        open_review(page, 'maybe-file')
        ask = page.get_by_role('article', name='Paper Comet (2018)', exact=True)
        ask.get_by_text('It already has a file in your library, so this file is left out.').wait_for()
        ask.get_by_role('button', name=re.compile('^Yes, it is Papierkomet')).click()
        ask.get_by_text('Papierkomet already has a file in your library, so these files are left out.').wait_for()
        ask.get_by_text('Papierkomet (2018)/Papierkomet.mkv').wait_for()
        page.locator('.intake-bar').get_by_text('1 file to add').wait_for()
        fits()
        # Opened again, they are among the files left out, with the same way back.
        open_review(page, 'maybe-file-later')
        out = page.locator('.intake-part', has=page.get_by_role('heading', name='Left out'))
        assert out.get_by_text('You said that this is Papierkomet in your library.').count() == 2
        fits()
        out.get_by_role('button', name='Change').first.click()
        ask.get_by_role('button', name=re.compile('^Yes, it is Papierkomet')).wait_for()
        assert data['sent'][-1][1] == dict(unsure=True)

        # Checking again waits until an answer is saved, or it would be refused.
        data.update(hold=True, held=[])
        again = page.get_by_role('button', name='Check again')
        assert again.is_enabled()
        ask.get_by_role('button', name=re.compile('^Yes, it is Tin Harbor')).click()
        page.locator('.intake-bar').get_by_text('Saving').wait_for()
        assert again.is_disabled(), 'Check again must wait for the answer'
        data['hold'] = False
        mock(data['held'].pop())
        page.locator('.intake-bar').get_by_text('Saving').wait_for(state='detached')
        assert not [path for path, _ in data['sent'] if path.endswith('/continue')]
    finally:
        page.unroute('**/api/v1/**', mock)

    # A request for a film with the same title and year gets the same warning, in both places.
    for again in (True, False):
        data = folder(1)
        data['titles']['t0'].update(near=0, lookAgain=again, libraryId='l0', libraryTitle='Paper Comet')
        data['listed'] = [dict(data['listed'][0], title='Paper Comet')]
        for id in ('f0-1080p', 'f0-480p'):
            data['files'][id].update(reason='imdb_duplicate')
        mock = serve(page, data)
        try:
            open_review(page, 'maybe-same-%s' % again)
            notice = page.get_by_role('region', name='1 movie cannot be told apart')
            notice.get_by_text('Requests stay open and can still download.').wait_for()
            assert notice.get_by_role('button', name='Check again').count() == int(again)
            notice.get_by_role('button', name='Show requested movie').click()
            assert notice.get_by_role('link').all_inner_texts() == ['Paper Comet (2018)']
            fits()
            page.get_by_role('button', name='Review and add').click()
            page.get_by_role('dialog').get_by_text('1 movie left out may already be requested. Hamster can still download').wait_for()
            page.keyboard.press('Escape')
        finally:
            page.unroute('**/api/v1/**', mock)

    # A few are open at once. If TMDB has no ID, there is nothing to check again.
    data = folder(2)
    for title in data['titles'].values():
        title['lookAgain'] = False
    mock = serve(page, data)
    try:
        open_review(page, 'maybe-few')
        page.get_by_text('The IMDb ID would tell, but TMDB does not know it.').wait_for()
        assert page.get_by_role('article').count() == 2
        assert not page.get_by_role('button', name='Check again').count()
        fits()
    finally:
        page.unroute('**/api/v1/**', mock)
