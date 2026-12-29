def check_tap_targets(page):
    """On a phone, the controls of the dashboard, Missing and Activity are big enough to hit."""
    from urllib.parse import parse_qs, urlsplit

    root = 'http://127.0.0.1:43337/'
    now = '2026-12-29T09:00:00Z'
    writes = []

    def download(n, title, status, **more):
        return dict(id=f'd{n}', title=title + '.2024.1080p', status=status, progress=42, createdAt=now,
                    clientType='sabnzbd', downloadClient='Primary', quality='Web 1080p', size='1073741824',
                    media=dict(movieId=f'm{n}', movieTitle=title), **more)
    queue = [download(1, 'Harbor Lights', 'downloading'), download(2, 'Night Train', 'paused'),
             download(3, 'City Lights', 'downloading'), download(4, 'Glass Harbor', 'paused'),
             download(5, 'Silver Coast', 'downloading', stalled=True, idleSeconds=7300)]
    failed = [download(6, 'Lost Signal', 'failed', severity='error', errorMessage='Unpacking failed'),
              download(7, 'North Pier', 'failed', severity='info', errorMessage='Already there')]
    imports = [download(8, 'Old Mill', 'importing', stuck=False), download(9, 'Basalt', 'importing', stuck=True)]
    events = [dict(id=f'h{n}', eventType=event, createdAt=now, data={}, sourceTitle='Basalt',
                   media=dict(movieId='m9', movieTitle='Basalt'))
              for n, event in enumerate(('grabbed', 'import_failed'))]

    def wanted(id, title, section='tvshows', group='show', total=3, **more):
        return dict(section=section, id=group, itemId=id, title=title, subtitle='S1 E2 · ' + id, art=None,
                    groupId=group, groupTitle='Skyline', groupTotal=total, season=1, seasonTotal=3,
                    downloading=False, search=None) | more
    missing = [wanted('e1', 'Skyline'), wanted('e2', 'Skyline', downloading=True),
               wanted('e3', 'Skyline', search=dict(checkedAt=now, phase='hold')),
               wanted('m1', 'River', 'movies', 'film', 1, season=None)]
    movies = [dict(id=f't{n}', title=title, section='movies', tmdbId=str(n), runtime=100, fit=True)
              for n, title in enumerate(('River', 'Basalt', 'Quiet Shore'))]

    def reply(path, query):
        status = query.get('status', [''])[0]
        rows = failed if status == 'failed' else imports if status == 'importing' else events
        return {
            'capabilities': dict(writable=True, jobs=False, media=['movies', 'tv', 'music', 'books']),
            'dashboard': dict(
                shelves={key: dict(owned=4210, wanted=n * 7, creators=9)
                         for n, key in enumerate(('movies', 'tvshows', 'albums', 'books'))},
                recent=[dict(row, art=None, imported=now) for row in movies],
                clients=0, indexers=0, prowlarr=False, stuck=[]),
            'activity/counts': dict(active=5, importing=1, failed=1, stalled=1, failedRoutine=1, archived=0,
                                    stuckImporting=1, unmatchedPending=2,
                                    unreachable=[dict(id='c', name='Backup', type='sabnzbd')]),
            'queue': queue,
            'queue/history': dict(data=rows, meta=dict(lastPage=3, currentPage=2, total=90)),
            'history': dict(data=events, meta=dict(lastPage=3, currentPage=2, total=90)),
            'history/summary': dict(summary=dict(grabbed=1)),
            'missing': dict(items=missing, total=120),
            'missing/search-all': None,
            'missing/search': dict(found=True, title='River', confirmToken='token', client=dict(name='Primary'),
                                   release=dict(title='River.2024.1080p', score=1, indexer='Source',
                                                quality=dict(name='Web 1080p'))),
            'user/resume': [dict(id=f'00000000-0000-0000-0000-0000000000e{n}', itemId=f'x{n}', kind='movie',
                                 section='movies', title=title, subtitle='2024', at=now, start=600,
                                 duration=6000, transcode=False)
                            for n, title in enumerate(('Night Train', 'River', 'Old Mill'))],
            'me/requests': dict(items=[dict(mediaType='movie', externalId='501', title='Silver Coast', status='available',
                                            createdAt=now, available=True, inQueue=False, votes=1)]),
            'user/next': [],
            'tonight': movies,
            'calendar': [dict(row, uid=row['id'], startDate='2027-01-05', hasFile=False) for row in movies],
        }.get(path, route_on)

    route_on = object()

    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        if route.request.method != 'GET' and path != 'missing/search':
            writes.append((route.request.method, path))
            return route.fulfill(json=dict(count=1, message=''))
        data = reply(path, parse_qs(url.query))
        return route.fallback() if data is route_on else route.fulfill(json=data)

    # For each control: how far a finger can be from its middle, and whether a neighbor took
    # part of what is drawn. Links inside a sentence are left out.
    measure = '''() => [...document.querySelectorAll(
        '.download-trigger, main :is(a[href], button, select, summary, input:not([type=checkbox]))')]
      .filter(e => e.getClientRects().length && !e.disabled && !e.closest('.wanted-hint, details:not([open]) > :not(summary)'))
      .map(e => {
        e.scrollIntoView({block: 'center', inline: 'center'})
        const r = e.getClientRects()[0], x = r.left + r.width / 2, y = r.top + r.height / 2
        const hit = (x, y) => e.contains(document.elementFromPoint(x, y))
        const reach = (dx, dy) => { let n = 0; while (n < 400 && hit(x + dx * (n + 1), y + dy * (n + 1))) n++; return n }
        const own = [[x, y], [r.left + 2, y], [r.right - 2, y], [x, r.top + 2], [x, r.bottom - 2]]
        return {
          name: (e.getAttribute('aria-label') || e.innerText || e.placeholder || '').trim().replace(/\\s+/g, ' '),
          kind: e.closest('.home-shelf') ? 'shelf' : e.closest('.activity-main strong') ? 'title'
            : e.closest('.home-actions') ? 'corner' : '',
          width: reach(-1, 0) + reach(1, 0) + 1, height: reach(0, -1) + reach(0, 1) + 1,
          stolen: own.some(([x, y]) => !hit(x, y)),
        }
      })'''
    pages = {
        '#/': '.home-tonight .detail-strip li',
        '#/tools/missing': '.wanted-row',
        '#/tools/activity': '.activity-manage',
        '#/tools/activity/failed': '.activity-transfer',
        '#/tools/activity/importing': '.activity-transfer',
        '#/tools/activity/history': '.activity-transfer',
    }
    state = page.context.storage_state()
    for width in (320, 390):
        context = page.context.browser.new_context(
            storage_state=state, viewport=dict(width=width, height=844), has_touch=True, is_mobile=True,
            color_scheme='dark' if width == 320 else 'light')
        phone = context.new_page()
        phone.set_default_timeout(12000)
        phone.route('**/api/v1/**', mock)
        for path, ready in pages.items():
            phone.goto(root + f'?qa=tap-{width}{path}')
            phone.locator(ready).first.wait_for()
            phone.wait_for_load_state('networkidle')
            if path == '#/tools/missing':
                phone.get_by_role('button', name='Search now for River').tap()
                phone.locator('.wanted-match').wait_for()
            found = phone.evaluate(measure)
            assert len(found) > 8, (path, found)
            for control in found:
                # Two links share a shelf. A title in Activity has its cover beside it as well.
                least = 32 if control['kind'] in ('shelf', 'title') else 44
                # Customize sits in a narrow corner beside a notice.
                wide = 32 if control['kind'] == 'corner' else 40 if control['kind'] else 44
                assert control['height'] >= least and control['width'] >= wide, (width, path, control)
                assert not control['stolen'], (width, path, control)
            if path == '#/' and phone.locator('.home-actions a').count():
                # Growing the hit area must not move the button out of its corner.
                box = phone.locator('.home-actions button').bounding_box()
                assert box['x'] + box['width'] >= width - 17, box
            assert phone.evaluate('document.body.scrollWidth <= innerWidth'), (width, path)

        # A tap at the edge reaches the nearest control, never the one next to it.
        def tap(locator, below_top):
            locator.evaluate("e => e.scrollIntoView({block: 'center'})")
            box = locator.bounding_box()
            phone.touchscreen.tap(box['x'] + box['width'] / 2, box['y'] + below_top)
        phone.goto(root + f'?qa=tap-near-{width}#/tools/activity')
        row = phone.locator('.activity-transfer').filter(has_text='Harbor Lights')
        row.wait_for()
        writes.clear()
        with phone.expect_response('**/queue/d1/pause'):
            tap(row.get_by_role('button', name='Pause Harbor Lights'), 43)
        assert [w for w in writes if w[1] != 'queue/refresh'] == [('POST', 'queue/d1/pause')], writes
        tap(phone.get_by_role('link', name='All errors'), 30)
        phone.wait_for_function("location.hash === '#/tools/activity/failed?severity=attention'")
        for link, below_top, target in (('> div > div a', 1, '#/tools/missing'), ('> div > a', -12, '#/tvshows')):
            phone.goto(root + f'?qa=tap-shelf-{width}-{below_top}#/')
            shelf = phone.locator('.home-shelf').nth(1).locator(link)
            shelf.wait_for()
            phone.wait_for_load_state('networkidle')
            tap(shelf, below_top)
            phone.wait_for_function('hash => location.hash === hash', arg=target)
        context.close()
