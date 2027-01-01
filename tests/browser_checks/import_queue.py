def check_import_queue(page):
    """A finished download says what it needs and gets into the library from its own row."""
    import os
    from urllib.parse import urlsplit

    base = 'http://127.0.0.1:43337/?qa=import-queue'
    now = '2026-12-30T22:10:00Z'

    def waiting(id, show, release, code=None, message=None, **more):
        return dict(id=id, title=release, status='importing', progress=100, stuck=bool(code), size='1733000000',
                    completedAt=now, downloadClient='SABnzbd', outputPath='/downloads/complete/' + release,
                    media=dict(tvShowId='show', tvShowTitle=show, seasonNumber=2, episodeNumber=int(release[-2:]),
                               episodeTitle='Tide'),
                    **{'import': dict(code=code, message=message)} if code else {}, **more)
    several = 'Several files could be the right one. Choose which to import.'
    exists = 'Your library already has a file for this title. Hamster never replaces it by itself.'
    pack = 'This download holds several items. Match its files to the library.'
    away = 'Hamster could not read the downloaded files. Check that they still exist and that the folder is mounted.'
    rows = [waiting('rivals', 'Skyline', 'Skyline.S02E03', 'choose', several),
            waiting('owned', 'Harbor', 'Harbor.S02E05', 'exists', exists),
            waiting('pack', 'Night Train', 'Night.Train.S02E01', 'pack', pack),
            waiting('away', 'Old Mill', 'Old.Mill.S02E07', 'missing', away),
            waiting('ready', 'Basalt', 'Basalt.S02E08'), waiting('next', 'Lantern', 'Lantern.S02E09')]
    moving = dict(id='moving', title='Silver.Coast.2024.2160p.WEB', status='downloading', progress=64, eta=840,
                  clientType='sabnzbd', downloadClient='SABnzbd', size='21474836480', remaining='7730941132',
                  media=dict(movieId='m1', movieTitle='Silver Coast'), createdAt=now)
    sent = []
    held = []

    def mock(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=True, media=['movies', 'tv']))
        if path == 'activity/counts':
            return route.fulfill(json=dict(active=1, importing=len(rows), failed=0, failedRoutine=0, archived=0,
                                           stuckImporting=sum(r['stuck'] for r in rows), unmatchedPending=0,
                                           stalled=0, unreachable=[]))
        if path == 'queue':
            return route.fulfill(json=[moving])
        if path == 'queue/history':
            return route.fulfill(json=dict(data=rows, meta=dict(lastPage=1, currentPage=1, total=len(rows))))
        if path == 'queue/rivals/files':
            return route.fulfill(json=dict(files=[
                dict(path='complete/s/one.mkv', name='one.mkv', size=1733000000, suggested=True),
                dict(path='complete/s/inner/two.mkv', name='inner/two.mkv', size=1690000000, suggested=True),
                dict(path='complete/s/sample.mkv', name='sample.mkv', size=31000000, suggested=False)]))
        if path.startswith('queue/') and route.request.method == 'POST':
            sent.append((path, route.request.post_data_json))
            if path == 'queue/ready/import' and not held:
                held.append(route)
                return None
            id, action = path.split('/')[1:]
            if id == 'away':
                return route.fulfill(status=409, json=dict(error=away, code='missing'))
            rows[:] = [r for r in rows if r['id'] != id]
            return route.fulfill(json=dict(message='Removed from the queue. Its files were kept.'
                                           if action == 'dismiss' else 'Imported into your library.'))
        return route.fallback()

    def fits():
        assert page.evaluate('document.documentElement.scrollWidth<=innerWidth'), page.url
        assert page.locator('.ws-body').evaluate('el=>el.scrollWidth<=el.clientWidth+1'), page.url

    def row(title):
        return page.locator('.activity-transfer').filter(has_text=title)

    def shot(name):
        if os.getenv('SHOTS'):
            page.screenshot(path=os.environ['SHOTS'] + '/' + name + '.png')

    page.route('**/api/v1/**', mock)
    try:
        # Bookmarks of the old sub-page land in the queue.
        page.goto(base + '#/tools/activity/importing')
        page.get_by_role('heading', name='Needs attention').wait_for()
        assert page.locator('.activity-nav a').count() == 5 and not page.locator('.activity-switch').count()
        for title, text, action in (('Skyline', several, 'Choose file'), ('Harbor', exists, 'Remove from queue'),
                                    ('Night Train', pack, 'Match files'), ('Old Mill', away, 'Import'),
                                    ('Basalt', 'Ready for your library.', 'Import')):
            row(title).get_by_text(text, exact=True).wait_for()
            assert row(title).locator('.activity-go').inner_text().strip() == action, title
        row('Skyline').get_by_role('button', name='Choose file').click()
        row('Skyline').get_by_text('inner/two.mkv').wait_for()
        for scheme in ('light', 'dark'):
            page.emulate_media(color_scheme=scheme)
            for width in (1280, 768, 390, 320):
                page.set_viewport_size(dict(width=width, height=900))
                fits()
                shot(f'queue-{width}-{scheme}')
        page.emulate_media(color_scheme=None)
        page.set_viewport_size(dict(width=1280, height=900))

        # Two equal candidates: nothing is chosen for the reader.
        confirm = row('Skyline').get_by_role('button', name='Import file')
        assert confirm.is_disabled()
        row('Skyline').get_by_label('inner/two.mkv').check()
        confirm.click()
        page.get_by_role('status').get_by_text('Imported Skyline · S02E03 · Tide.', exact=True).wait_for()
        assert sent[-1] == ('queue/rivals/import', dict(path='complete/s/inner/two.mkv')), sent

        # One press starts a copy, and no second one can start next to it.
        row('Basalt').get_by_role('button', name='Import').click()
        row('Basalt').get_by_text('Importing…').wait_for()
        assert row('Lantern').get_by_role('button', name='Import').is_disabled()
        rows[:] = [r for r in rows if r['id'] != 'ready']
        held[0].fulfill(json=dict(message='Imported into your library.'))
        row('Basalt').wait_for(state='detached')

        page.once('dialog', lambda d: d.accept())
        row('Harbor').get_by_role('button', name='Remove from queue').click()
        row('Harbor').wait_for(state='detached')
        assert sent[-1][0] == 'queue/owned/dismiss', sent

        # The rest in one go. What fails keeps its reason.
        page.get_by_role('button', name='Import all 2').click()
        page.get_by_text('Imported 1 of 2. The others say what they need.', exact=True).wait_for()
        assert row('Old Mill').count() == 1 and not row('Lantern').count()
        assert row('Night Train').get_by_role('link', name='Match files').get_attribute('href') \
            == '#/tools/imports?match=pack'
        row('Old Mill').get_by_role('button', name='Details').click()
        row('Old Mill').get_by_text('/downloads/complete/Old.Mill.S02E07', exact=True).wait_for()
        fits()
    finally:
        page.unroute('**/api/v1/**', mock)


EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/queue/away/import', 409)]
