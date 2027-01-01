def check_needs_you(page):
    """Administrators get one list of what waits for them. Members never see or ask for it."""
    from urllib.parse import urlsplit

    from browser_helpers import wait_shown

    root = 'http://127.0.0.1:43337/'
    original = page.viewport_size
    ids = ['00000000-0000-0000-0000-0000000000e' + str(n) for n in range(6)]
    admin = [True]
    asked = []
    private = {'requests/pending', 'reports/count', 'system/health-summary'}
    counts = dict(active=2, importing=2, failed=3, stalled=1, failedRoutine=9, archived=4,
                  stuckImporting=1, unmatchedPending=5, unreachable=[])
    quiet = dict(counts, failed=0, stalled=0, stuckImporting=0)

    def wanted(n, title, status):
        return dict(mediaType='movie', externalId=str(500 + n), title=title, year=2024, status=status,
                    createdAt='2026-12-20T10:00:00Z', section=None, id=None, available=status == 'available',
                    inQueue=False, progress=None, posterUrl=None, genres=None, votes=1)
    # The failed request is one of the three failed downloads, so it is not counted twice.
    waiting = [wanted(0, 'City Lights', 'pending'), wanted(1, 'Old Mill', 'pending'),
               wanted(2, 'Lost Signal', 'failed')]
    folders = [dict(name='Movies', status='error', problem='unmounted'),
               dict(name='Television', status='error', problem='stalled'),
               dict(name='Books', status='ok', problem=None)]
    state = {}
    def fill():
        state.update(counts=counts, waiting=waiting, folders=folders, reports=2, stuck=['Basalt.2024.1080p'])

    def mock(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        asked.append(path)
        if path == 'me':
            return route.fulfill(json=dict(id=ids[0], email='sam@example.test', fullName='Sam', isAdmin=admin[0]))
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=False, media=['movies', 'tv', 'books']))
        if path == 'dashboard':
            data = route.fetch().json()
            return route.fulfill(json=dict(data, stuck=state['stuck'] if admin[0] else []))
        if path == 'activity/counts':
            return route.fulfill(json=state['counts'])
        if path == 'requests/pending':
            return route.fulfill(json=dict(items=state['waiting']))
        if path == 'me/notices':
            return route.fulfill(json=dict(requests={}, items=[dict(id=ids[5], title='Silver Coast', answer='ready',
                mediaType='movie', art=None, section='movies', item=ids[5], reason=None, seasons=[],
                requests=[dict(id=ids[5], askedAt='1', marks=dict(ready=1))],
                play=dict(kind='movie', files=[dict(id=ids[4], title='Silver Coast')]))]))
        if path == 'reports/count':
            return route.fulfill(json=dict(open=state['reports']))
        if path == 'system/health-summary':
            level = 'ok' if all(f['status'] == 'ok' for f in state['folders']) else 'error'
            return route.fulfill(json=dict(level=level, checkedAt='2026-12-29T10:00:00Z', checks=[],
                                           rootFolders=state['folders']))
        if path == 'user/resume':
            return route.fulfill(json=[dict(id=ids[1], itemId=ids[1], kind='movie', section='movies',
                title='Night Train', subtitle='2024', at='2026-12-28T20:00:00Z', start=600, duration=6000,
                transcode=False)])
        if path in ('user/next', 'queue'):
            return route.fulfill(json=[])
        return route.fallback()

    panel = page.get_by_role('region', name='Needs you')
    home = page.locator('.home')
    status = page.get_by_label('Library status')
    playing = page.get_by_role('region', name='Continue playing')
    expected = [
        ('2 requests to approve', '#/tools/watchlist/pending'),
        ('3 failed downloads', '#/tools/activity/failed?severity=attention'),
        ('1 stalled download', '#/tools/activity'),
        ('1 stuck import', '#/tools/activity'),
        ('2 unreachable folders', '#/tools/system'),
        ('2 open reports', '#/tools/activity/reports'),
    ]
    def opened(name):
        page.goto(root + '?qa=needs-' + name + '#/')
        wait_shown(playing.locator('.home-continue').first)
        page.locator('.home-shelf').first.wait_for()

    fill()
    page.route('**/api/v1/**', mock)
    try:
        for width in (320, 390, 1280):
            for scheme in ('light', 'dark'):
                page.emulate_media(color_scheme=scheme)
                page.set_viewport_size(dict(width=width, height=844))
                opened(f'{width}-{scheme}')
                page.wait_for_function("document.querySelectorAll('.needs-you li').length === 6")
                links = panel.get_by_role('link')
                assert [(a.locator('> span').inner_text().split('\n')[0], a.get_attribute('href'))
                        for a in links.all()] == expected
                # The badge is the sum of the rows.
                assert panel.get_by_role('heading').text_content() == 'Needs you 11'
                panel.get_by_text('Movies, Television · imports paused', exact=True).wait_for()
                panel.get_by_text('Basalt.2024.1080p', exact=True).wait_for()

                # Nothing is reported twice, and the person's own notice stays outside.
                page.wait_for_load_state('networkidle')
                assert not status.locator('.attention').count(), status.inner_text()
                text = home.inner_text()
                for once in ('failed download', 'stalled download', 'Television', 'to approve', 'Silver Coast'):
                    assert text.count(once) == 1, (once, text)
                assert not panel.get_by_text('Silver Coast').count()
                answers = page.get_by_role('region', name='Your requests')
                answers.get_by_role('button', name='Play Silver Coast').wait_for()

                assert page.evaluate('document.body.scrollWidth <= innerWidth'), width
                box, row = panel.bounding_box(), playing.bounding_box()
                own = answers.bounding_box()
                assert box['y'] < own['y'] < row['y']
                for a in links.all():
                    assert a.evaluate('e => e.scrollWidth <= e.clientWidth')
                    assert a.bounding_box()['height'] >= (44 if width < 640 else 36)
                assert box['height'] <= (240 if width < 640 else 150), box
                if width == 1280:
                    # The section stays beside the status panel, with the shelves right below the answers.
                    assert status.bounding_box()['x'] > box['x'] + box['width']
                    assert 0 < own['y'] - box['y'] - box['height'] < 40, (box, own)
                    assert 0 < row['y'] - own['y'] - own['height'] < 90, (own, row)

        # Tab walks the rows in order with a visible focus ring, and Enter opens each one.
        for n, (label, href) in enumerate(expected):
            opened(f'keys-{n}')
            page.wait_for_function("document.querySelectorAll('.needs-you li').length === 6")
            panel.get_by_role('link').first.focus()
            for _ in range(n):
                page.keyboard.press('Tab')
            focused = page.evaluate("""() => {
                const e = document.activeElement
                return [e.getAttribute('href'), e.matches(':focus-visible'), getComputedStyle(e).outlineStyle]}""")
            assert focused[:2] == [href, True] and focused[2] != 'none', (label, focused)
            page.keyboard.press('Enter')
            page.wait_for_function('href => location.hash === href', arg=href)
            panel.wait_for(state='detached')

        # Only what is left is counted, in the singular, and an empty list takes no space.
        state.update(counts=quiet, waiting=waiting[:1], folders=folders[2:], reports=0, stuck=[])
        opened('one')
        page.wait_for_load_state('networkidle')
        panel.get_by_role('link', name='1 request to approve', exact=True).wait_for()
        assert panel.get_by_role('heading').text_content() == 'Needs you 1' and panel.get_by_role('link').count() == 1
        state.update(waiting=waiting[2:])
        with page.expect_response('**/api/v1/requests/pending'), page.expect_response('**/api/v1/reports/count'), \
                page.expect_response('**/api/v1/system/health-summary'):
            opened('empty')
        page.wait_for_load_state('networkidle')
        assert not panel.count() and not page.locator('.needs-you').count()

        # A member with the same problems around sees none of it, and never requests it.
        fill()
        admin[0] = False
        asked.clear()
        opened('member')
        page.get_by_role('region', name='Your requests').get_by_text('Silver Coast').wait_for()
        status.get_by_role('link', name='3 failed downloads').wait_for()
        page.wait_for_load_state('networkidle')
        assert not panel.count() and not private & set(asked), asked
        for hidden in ('to approve', 'open report', 'unreachable', 'Television', 'Basalt'):
            assert hidden not in home.inner_text(), hidden
        # The server refuses a member who asks anyway: crates/watchlist and tests/smoke.mjs.
    finally:
        page.unroute('**/api/v1/**', mock)
        page.emulate_media(color_scheme=None)
        page.set_viewport_size(original)
