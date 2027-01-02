def check_activity(page):
    from urllib.parse import parse_qs, urlsplit

    original = page.viewport_size
    title = 'Harbor Lights'
    source = 'Harbor.Lights.2024.1080p.' + 'LongReleaseName' * 5 + '.mkv'
    requests = []
    bulk = []
    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        params = parse_qs(url.query)
        if path == 'capabilities':
            data = dict(writable=True, jobs=False, media=['movies', 'tv'])
        elif path == 'activity/counts':
            # A retry loop of routine failures must not raise the Failed badge.
            data = dict(active=1, importing=0, failed=0, failedRoutine=13442, archived=0,
                        stuckImporting=0, unmatchedPending=2,
                        unreachable=[dict(id='backup', name='Backup client', type='sabnzbd')])
        elif path == 'queue':
            data = [dict(id='job', title=source, media=dict(movieId='movie', movieTitle=title),
                         status='downloading', progress=42, eta=120, clientType='transmission',
                         downloadClient='Primary client', size='1073741824', remaining='622770258')]
        elif path == 'queue/history' and params.get('status') == ['failed']:
            requests.append(params)
            data = dict(data=[],meta=dict(lastPage=1,currentPage=1,total=0))
        elif path == 'queue/archive-failures':
            body = route.request.post_data_json
            bulk.append(body)
            data = dict(count=13442, before=1767225600000,
                        batch=None if body.get('dryRun') or body.get('restore') else 'batch-1')
        elif path == 'history/summary':
            data = dict(summary=dict(grabbed=11, import_completed=7, download_failed=2, import_failed=1))
        elif path == 'history':
            requests.append(params)
            data = dict(data=[dict(id='entry', eventType='import_completed',
                                  createdAt='2026-03-15T13:00:00Z', data=dict(filesImported=2),
                                  sourceTitle=title if params.get('q') == ['harbor lights'] else 'Nightfall')])
            if params.get('q') == ['repeated grabs']:
                # Two grabs of one title differ only by release name.
                data = dict(data=[dict(id=group, eventType='download_failed',
                                      createdAt='2026-03-15T13:00:00Z', data={},
                                      errorMessage='Unpacking failed, CRC error',
                                      media=dict(movieId='movie', movieTitle=title),
                                      sourceTitle=source.replace('.mkv', '-' + group))
                                 for group in ('ONE', 'TWO')])
        elif path == 'imports/roots':
            data = [dict(id='root', name='Films', media='movies')]
        elif path in ('imports/sources', 'imports/targets'):
            data = []
        elif path == 'files/browse-completed':
            data = dict(entries=[dict(relativePath='done/' + source, kind='movie')],
                        importing=[], truncated=False, skipped=0)
        elif path == 'downloadclients':
            data = [dict(id='client', name='Primary client')]
        elif path == 'downloadclients/client/browse':
            folder = params.get('path', [''])[0]
            data = (dict(path='/downloads/done', parentPath='/downloads',
                         items=[dict(name=source, path='/downloads/done/' + source,
                                     isDirectory=False, size=1048576)]) if folder == '/downloads/done'
                    else dict(path='/downloads', items=[
                        dict(name='done', path='/downloads/done', isDirectory=True)]))
        elif path == 'unmatched/stats':
            data = dict(pending=2, ignored=0, matched=0)
        elif path == 'unmatched':
            data = [dict(id='movie', fileName=source, relativePath='done/' + source,
                         mediaType='movies', rootFolderId='root', size='1048576'),
                    dict(id='song', fileName='Sunrise.flac', mediaType='music')]
        else:
            return route.fallback()
        route.fulfill(json=data)

    def fits():
        assert page.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1'), page.url
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), page.url

    page.route('**/api/v1/**', mock)
    try:
        page.set_viewport_size(dict(width=320, height=800))
        # A separate document keeps these fixtures out of later React Query caches.
        page.goto('http://127.0.0.1:43337/?qa=activity#/movies')
        page.locator('.download-trigger').click()
        page.locator('.download-flyout').get_by_text(title,exact=True).click()
        page.get_by_role('heading',name='Selected transfer').wait_for()
        page.get_by_role('link',name='Show all transfers').click()
        nav = page.locator('.activity-nav')
        page.get_by_text('Backup client unreachable', exact=True).wait_for()
        assert page.get_by_label('Download progress for ' + title).evaluate('el=>el.value') == 42
        page.locator('.activity-transfer').get_by_role('button', name='Details').click()
        page.get_by_text(source, exact=True).wait_for()
        fits()
        page.goto('http://127.0.0.1:43337/?qa=activity#/tools/activity/failed?severity=routine')
        page.get_by_label('Failure type').locator('option[value=routine]').filter(has_text='13,442').wait_for(state='attached')
        tab = page.locator('.activity-nav').get_by_role('link', name='Failed')
        assert tab.inner_text().strip() == 'Failed', tab.inner_text()
        prompts = []
        page.once('dialog', lambda d: (prompts.append(d.message), d.accept()))
        page.get_by_role('button', name='Archive all routine').click()
        page.get_by_text('Archived 13,442 failures.', exact=True).wait_for()
        assert 'Archive all 13,442 routine failures?' in prompts[0], prompts
        assert bulk[:2] == [dict(restore=False, dryRun=True),
                            dict(restore=False, before=1767225600000)], bulk
        page.get_by_role('button', name='Undo', exact=True).click()
        page.get_by_text('Restored 13,442 failures.', exact=True).wait_for()
        assert bulk[2] == dict(restore=True, batch='batch-1'), bulk
        fits()
        page.get_by_label('Search failures').fill('disk full')
        page.get_by_label('Search failures').press('Enter')
        page.get_by_text('No matching failures',exact=True).wait_for()
        assert requests[-1]['severity']==['routine'] and requests[-1]['q']==['disk full'],requests
        fits()
        nav.get_by_role('link', name='History').click()
        page.get_by_text('Last 7 days: 11 grabbed, 7 imported, 3 failed', exact=True).wait_for()
        page.get_by_role('button', name='Imported', exact=True).click()
        page.get_by_label('Search history').fill('harbor lights')
        page.get_by_label('Search history').press('Enter')
        page.get_by_text(title, exact=True).wait_for()
        page.get_by_text('2 files', exact=True).wait_for()
        assert requests[-1].get('eventType') == ['import_completed'], requests
        fits()
        page.get_by_label('Search history').fill('repeated grabs')
        page.get_by_label('Search history').press('Enter')
        for group in ('ONE', 'TWO'):
            release = source.replace('.mkv', '-' + group)
            row = page.locator('.activity-transfer').filter(has_text=release)
            row.get_by_text(release, exact=True).wait_for()
            row.get_by_text('Unpacking failed, CRC error', exact=True).wait_for()
        fits()
        # Links from before the sub-pages were merged.
        page.goto('http://127.0.0.1:43337/?qa=activity#/tools/activity/completed')
        page.locator('.activity-switch [aria-pressed=true]').filter(has_text='Imported').wait_for()
        nav.get_by_role('link', name='Import').click()
        page.get_by_text('done/' + source, exact=True).wait_for()
        fits()
        page.get_by_role('button', name='Import done/' + source, exact=True).click()
        page.get_by_role('heading', name='Import a file').wait_for()
        fits()
        page.get_by_role('button', name='Download folder', exact=True).click()
        page.get_by_role('button', name='Browse clients', exact=True).click()
        page.get_by_label('Download client', exact=True).select_option('client')
        page.get_by_role('button', name='done', exact=True).click()
        page.get_by_role('link', name='Download ' + source).wait_for()
        fits()
        page.get_by_role('button', name='Up', exact=True).click()
        page.get_by_role('button', name='done', exact=True).wait_for()
        page.get_by_role('link', name='Library folders', exact=True).click()
        page.get_by_label('Registered folder').wait_for()
        fits()
        page.get_by_role('link', name='Unmatched files').click()
        page.get_by_text('Sunrise.flac', exact=True).wait_for()
        fits()
        page.get_by_label('Media on this page').select_option('movies')
        assert not page.get_by_text('Sunrise.flac', exact=True).count()
        page.get_by_text(source, exact=True).wait_for()
    finally:
        page.unroute('**/api/v1/**', mock)
        page.set_viewport_size(original)
