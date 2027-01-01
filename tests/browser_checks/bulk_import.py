import re

EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/imports/folders/c1/add', 409)]

def check_bulk_import(page):
    """Add a whole folder: answer questions, preview, a refused and a second try, undo. Keyboard and phone."""
    hits = [dict(title='Twin Ferns', year=1998, providerId=str(n), overview='Invented.') for n in (1, 2)]
    show = dict(title='Tidal Row', year=2014, providerId='7')
    guide = [[0, 1, 'Bonus'], [1, 1, 'Slack'], [1, 2, 'Neap'], [2, 1, 'Rip'], [2, 2, 'Swell']]

    def title(id, section, name, year, state, **more):
        return dict(dict(id=id, section=section, name=name, year=year, state=state, reason=None, error=None,
                         options=[], choice=None, libraryId=None, guide=[]), **more)

    def file(id, owner, path, state='ready', season=None, episodes=(), name=None, **more):
        ready = state == 'ready'
        return dict(dict(id=id, titleId=owner, path=path, size=1600000000, season=season, episodes=list(episodes),
                         episodeTitle=name, fixed=False, state=state, reason=None, detail=None, target=id,
                         selectable=ready, selected=ready), **more)

    titles = dict(
        m=title('m', 'movies', 'Brass Weather', 2009, 'clear', choice=dict(title='Brass Weather', year=2009, providerId='3')),
        t=title('t', 'movies', 'Twin Ferns', 1998, 'choice', reason='several', options=hits),
        s=title('s', 'tvshows', 'Tidal Row', 2014, 'clear', choice=show, options=[show], guide=guide))
    twice = dict(state='choice', season=1, episodes=[2], name='Neap', reason='duplicate', target='s/1/2', selectable=True)
    files = {row['id']: row for row in [
        file('m1', 'm', 'Brass Weather (2009)/' + 'Brass.Weather.' * 9 + '2009.mkv'),
        file('t1', 't', 'Twin Ferns (1998).mkv', 'choice', reason='several'),
        file('e1', 's', 'Tidal Row (2014)/S01E01.mkv', season=1, episodes=[1], name='Slack'),
        file('e0', 's', 'Tidal Row (2014)/S00E01.mkv', season=0, episodes=[1], name='Bonus'),
        file('a', 's', 'Tidal Row (2014)/S01E02 1080p.mkv', **twice), file('b', 's', 'Tidal Row (2014)/S01E02 480p.mkv', **twice),
        file('d', 's', 'Tidal Row (2014)/S02E01E02.mkv', 'choice', season=2, episodes=[1, 2], reason='several_episodes'),
        file('o', 'm', 'Old Lantern (1990).mkv', 'out', reason='has_file', detail='Elsewhere/Old Lantern.mkv')]}
    phase, sent, refuse, revision, undone = ['none'], [], [True], [0], [None]

    def state():
        chosen = [f for f in files.values() if f['selected']]
        movies = [f for f in chosen if f['season'] is None]
        totals = dict(files=len(files), selected=len(chosen), movies=len(movies), episodes=len(chosen) - len(movies),
                      newMovies=len(movies), newShows=1, filled=0, requested=0, downloading=0, upgrades=0, open=0)
        return dict(titles=list(titles.values()), files=list(files.values()), totals=totals, revision=str(revision[0]))

    def mock(route):
        request = route.request
        path = request.url.split('/api/v1/')[1]
        body = request.post_data_json if request.method in ('POST', 'PATCH') else None
        if body is not None and path.startswith('imports/'):
            sent.append((path, body))
        if path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['movies', 'tv', 'music', 'books'])
        elif path == 'imports/folders' and body is None:
            data = dict(roots=[dict(id='r', name='Old collection', path='/media/old', media=None)], checks=[], lookup=True)
        elif path == 'imports/folders':
            phase[0], data = 'review', dict(id='c1')
        elif path == 'imports/folders/c1':
            data = dict(state(), id='c1', root='Old collection', path='/media/old', phase=phase[0], registered=4, skipped=0,
                        partial=False, error=None, interrupted=phase[0] == 'adding', offline=phase[0] == 'adding', undoneAt=undone[0], lookup=True, unproven=True,
                        progress=dict(files=8, titles=3, lookedUp=3, queued=4, done=2, added=2, failed=0))
            if phase[0] == 'adding':
                data['error'] = 'The library storage is not responding.'
        elif path == 'imports/folders/c1/titles/t':
            revision[0] += 1
            titles['t'].update(state='chosen', reason=None, choice=body['title'])
            files['t1'].update(state='ready', reason=None, selectable=True, selected=True)
            data = state()
        elif path == 'imports/folders/c1/files':
            revision[0] += 1
            if 'episode' in body:
                files['d'].update(season=body['season'], episodes=[body['episode']], episodeTitle='Swell', state='ready',
                                  fixed=True, reason=None, selectable=True, selected=True)
            for id in body['ids'] if 'selected' in body else []:
                files[id]['selected'] = body['selected']
            data = state()
        elif path == 'imports/folders/c1/add':
            if refuse[0]:
                refuse[0] = False
                revision[0] += 1
                return route.fulfill(status=409, json=dict(error='Your library or this review changed in the meantime.'))
            phase[0], data = 'adding', dict(id='c1')
        elif path == 'imports/folders/c1/continue':
            phase[0], data = 'added', dict(id='c1')
            for f in files.values():
                f.update(state='added' if f['selected'] else f['state'], selected=False)
        elif path == 'imports/folders/c1/undo' and body is None:
            data = dict(remove=2, restore=0, files=0 if undone[0] else 5, wanted=0, waiting=0, paused=False, running=False, revision='r', stays=[dict(section='movies', id='x', title='Brass Weather',
                        year=2009, files=1, reasons=['used', 'requested'])])
        elif path == 'imports/folders/c1/undo':
            data = dict(id='c1')
            undone[0] = '2026-01-01T00:00:00Z'
            for f in files.values():
                f.update(state='undone' if f['state'] == 'added' and f['id'] != 'm1' else f['state'])
        else:
            return route.fallback()
        route.fulfill(json=data)

    def fits():
        assert page.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1'), page.viewport_size
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), page.viewport_size

    def press(locator, key='Enter'):
        # Focus does not wait for a disabled button, a trial click does.
        locator.click(trial=True)
        locator.focus()
        page.keyboard.press(key)

    page.route('**/api/v1/**', mock)
    try:
        page.goto('http://127.0.0.1:43337/?qa=bulk-import#/tools/imports/library')
        press(page.get_by_role('button', name='Add a folder', exact=True))
        press(page.get_by_role('button', name='Check folder'))
        heading = page.get_by_role('heading', name='Review Old collection')
        heading.wait_for()
        assert heading.evaluate('el => el === document.activeElement')
        for width, scheme in ((320, 'dark'), (390, 'light'), (1280, 'light')):
            page.set_viewport_size(dict(width=width, height=844))
            page.emulate_media(color_scheme=scheme)
            fits()
        bar = page.locator('.intake-bar')
        bar.get_by_text('3 files to add').wait_for()
        ask = lambda name: page.get_by_role('article', name=name, exact=True)
        shows = ask('Tidal Row (2014)')
        for text in ('Season 1', 'Specials', 'S01E01', 'S00E01', 'Slack', 'Bonus'):
            shows.get_by_text(text, exact=True).wait_for()

        # Nothing doubtful is selected until someone answers, and answers stay in place.
        press(ask('Twin Ferns (1998)').get_by_role('button', name='Twin Ferns 1998').nth(1))
        ask('Twin Ferns (1998)').get_by_text('Will be added as Twin Ferns (1998).').wait_for()
        assert sent[-1][1]['title']['providerId'] == '2', sent[-1]
        press(ask('Tidal Row (2014) · S01E02').get_by_role('button', name='1080p'), 'Space')
        double = ask('Tidal Row (2014) · S02E01–E02')
        assert not double.get_by_role('checkbox').count()
        double.get_by_role('combobox').select_option('2/2')
        press(double.get_by_role('button', name='Use episode'))
        assert ask('Tidal Row (2014) · S02E02').get_by_role('checkbox').is_checked()
        bar.get_by_text('6 files to add').wait_for()

        # Cancel returns to the button. A refused addition says why and can be tried again.
        review = page.get_by_role('button', name='Review and add')
        press(review)
        dialog = page.get_by_role('dialog', name='Add 6 files from Old collection?')
        dialog.get_by_text('Nothing is moved, renamed or copied.').wait_for()
        # The folder is new, so its mount must be confirmed by the administrator.
        add = dialog.get_by_role('button', name='Add 6 files')
        mounted = dialog.get_by_role('checkbox', name='The storage for /media/old is connected')
        assert add.is_disabled()
        page.keyboard.press('Escape')
        dialog.wait_for(state='detached')
        assert review.evaluate('el => el === document.activeElement')
        assert not any(path.endswith('/add') for path, _ in sent)
        press(review)
        press(mounted, 'Space')
        press(add)
        page.get_by_text('Your library or this review changed in the meantime.').wait_for()
        press(review)
        press(mounted, 'Space')
        press(add)
        # The share goes away halfway. The page says how to go on and keeps the progress.
        page.get_by_role('heading', name='Paused: Old collection').wait_for()
        page.get_by_text('2 of 6 files done').wait_for()
        page.get_by_text('none is added twice').wait_for()
        for width in (320, 1280):
            page.set_viewport_size(dict(width=width, height=844))
            fits()
        press(page.get_by_role('button', name='Continue'))
        page.get_by_role('heading', name='Added 2 movies and 4 episodes').wait_for()
        assert [body for path, body in sent if path.endswith('/add')] == [dict(revision=n, mounted=True) for n in ('3', '4')], sent

        page.set_viewport_size(dict(width=390, height=844))
        fits()
        press(page.get_by_role('button', name='Undo…'))
        undo = page.get_by_role('dialog', name='Undo this addition?')
        why = '1 file · someone played, watched or saved it, requested'
        undo.get_by_text(why).wait_for()
        undo.get_by_text('No file is deleted, moved or changed.').wait_for()
        press(undo.get_by_role('button', name=re.compile('^Undo 5')))
        page.get_by_text('taken out of your library again').wait_for()
        # What undo left alone keeps its reason on the page, and undo has nothing more to do.
        page.get_by_role('heading', name='Added 1 movie').wait_for()
        page.get_by_role('heading', name='Used or changed since, so undo left them alone').wait_for()
        page.get_by_text(why).wait_for()
        press(page.get_by_role('button', name='Undo…'))
        undo.get_by_text(why).wait_for()
        assert undo.get_by_role('button', name='Undo 0 files').is_disabled()
        page.keyboard.press('Escape')
        undo.wait_for(state='detached')
        fits()
    finally:
        page.unroute('**/api/v1/**', mock)
