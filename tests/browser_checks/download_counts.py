def check_download_counts(page):
    """The header, Needs you and Activity agree on one queue, and only problems are red."""
    from urllib.parse import parse_qs, urlsplit

    root = 'http://127.0.0.1:43337/'
    original = page.viewport_size

    def entry(n, title, status, **more):
        key = 'm' + str(n)
        return dict(id='d' + str(n), title=title, status=status, progress=40, createdAt='2026-12-28T10:00:00Z',
                    media=dict(movieId=key, movieTitle=title), **more)
    settling = 'The download just finished. It can be imported in a minute.'
    mixed = [
        entry(1, 'Harbor Lights', 'downloading'), entry(2, 'Night Train', 'downloading'),
        entry(3, 'City Lights', 'queued'), entry(4, 'Silver Coast', 'downloading', stalled=True, idleSeconds=7300),
        entry(5, 'Old Mill', 'importing', stuck=False, **{'import': dict(code='settling', message=settling)}),
        entry(6, 'Basalt', 'importing', stuck=True, **{'import': dict(code='choose', message='Choose a file.')}),
        entry(7, 'Lost Signal', 'failed', severity='error'), entry(8, 'Private Eyes', 'failed', severity='error'),
        entry(9, 'Skyline', 'failed', severity='error'),
        entry(10, 'Winter Road', 'failed', severity='warning'), entry(11, 'Quiet Bay', 'failed', severity='info'),
    ]
    active = ('queued', 'downloading', 'paused')
    # Two of the four share a name, so only the ID tells which one is down.
    configured = [dict(id=key, name=name, type=kind, enabled=enabled, priority=1,
                       host='127.0.0.1', port=8080) for key, name, kind, enabled in (
        ('c1', 'Basement', 'sabnzbd', True), ('c2', 'Basement', 'transmission', True),
        ('c3', 'A torrent client with quite a long name', 'qbittorrent', True), ('c4', 'Old box', 'nzbget', False))]
    state = dict(rows=mixed, admin=True, clients=[])

    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        params = parse_qs(url.query)
        rows = state['rows']
        count = lambda test: sum(1 for r in rows if test(r))
        if path == 'me':
            return route.fulfill(json=dict(id='u1' if state['admin'] else 'u2', email='sam@example.test',
                                           fullName='Sam', isAdmin=state['admin']))
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=False, media=['movies', 'tv']))
        if path == 'activity/counts':
            return route.fulfill(json=dict(
                active=count(lambda r: r['status'] in active), stalled=count(lambda r: r.get('stalled')),
                importing=count(lambda r: r['status'] == 'importing'), stuckImporting=count(lambda r: r.get('stuck')),
                failed=count(lambda r: r.get('severity') == 'error'),
                failedRoutine=count(lambda r: r.get('severity') in ('warning', 'info')),
                archived=0, unmatchedPending=0, unreachable=state['clients']))
        if path == 'queue':
            return route.fulfill(json=[r for r in rows if r['status'] in active])
        if path == 'queue/history':
            severity = params.get('severity', ['all'])[0]
            found = [r for r in rows if r['status'] == params['status'][0]
                     and (severity == 'all' or (r['severity'] == 'error') == (severity == 'attention'))]
            if not state['admin']:
                # Members are not told the importer's reason.
                found = [{k: v for k, v in r.items() if k != 'import'} for r in found]
            return route.fulfill(json=dict(data=found, meta=dict(lastPage=1, currentPage=1, total=len(found))))
        if path == 'downloadclients':
            return route.fulfill(json=configured)
        if path.startswith('downloadclients/') and route.request.method == 'PUT':
            client = next(c for c in configured if c['id'] == path.split('/')[1])
            client['enabled'] = route.request.post_data_json['enabled']
            state['clients'] = [c for c in state['clients'] if c['enabled']]
            return route.fulfill(json=client)
        if path == 'requests/pending':
            return route.fulfill(json=dict(items=[]))
        if path == 'reports/count':
            return route.fulfill(json=dict(open=0))
        if path == 'system/health-summary':
            return route.fulfill(json=dict(level='ok', checks=[], rootFolders=[]))
        if path in ('user/resume', 'user/next'):
            return route.fulfill(json=[])
        return route.fallback()

    trigger = page.locator('.download-trigger')
    flyout = page.locator('.download-flyout')
    panel = page.get_by_role('region', name='Needs you')
    visits = [0]

    def opened(route, ready):
        # A new document, so no count is left over from the previous state.
        visits[0] += 1
        with page.expect_response('**/api/v1/activity/counts'):
            page.goto(f'{root}?qa=counts-{visits[0]}#/{route}')
        page.locator(ready).first.wait_for()

    def figures():
        return [(e.inner_text().strip(), e.get_attribute('data-alert') is not None)
                for e in trigger.locator('> span').all()]

    def is_red(locator):
        return locator.evaluate("""e => { const probe = document.createElement('i')
            probe.style.color = 'var(--red)'; e.append(probe)
            const same = getComputedStyle(probe).color === getComputedStyle(e).color
            probe.remove(); return same }""")

    problems = [
        ('3 failed downloads', '#/tools/activity/failed?severity=attention', ['Lost Signal', 'Private Eyes', 'Skyline']),
        ('1 stalled download', '#/tools/activity', ['Silver Coast']),
        ('1 stuck import', '#/tools/activity', ['Basalt']),
    ]

    def group(name):
        return page.locator('.activity-group').filter(has=page.get_by_role('heading', name=name))

    page.route('**/api/v1/**', mock)
    try:
        for admin in (True, False):
            state.update(admin=admin, rows=mixed)
            for scheme in ('light', 'dark'):
                page.emulate_media(color_scheme=scheme)
                for width in (320, 390, 1280):
                    page.set_viewport_size(dict(width=width, height=844))
                    opened('movies', '.download-trigger')
                    # Three transfers and one import move. Five things need someone.
                    assert figures() == [('4', False), ('5', True)], figures()
                    assert trigger.get_attribute('aria-label') == 'Downloads: 4 in progress, 5 need attention'
                    assert [is_red(e) for e in trigger.locator('> span').all()] == [False, True]
                    assert page.evaluate('document.body.scrollWidth <= innerWidth'), width
                    header = trigger.locator('xpath=ancestor::*[contains(@class,"actions")][1]')
                    assert header.evaluate('e => e.getBoundingClientRect().right <= innerWidth'), width

                    opened('tools/activity', '.activity-group')
                    page.get_by_role('heading', name='Needs attention 5').wait_for()
                    assert not trigger.count()
                    queue = page.locator('.activity-nav a').first
                    # The Failed tab beside it counts the other three.
                    assert queue.locator('> span').evaluate_all(
                        "es => es.map(e => [e.firstChild.data, !!e.dataset.alert])") == [['4', False], ['2', True]]
                    # Each of the four moving and five others is listed once.
                    group('Needs attention 5').get_by_text('Skyline', exact=True).wait_for()
                    group('Ready to import 1').get_by_text('Old Mill', exact=True).wait_for()
                    assert group('Needs attention 5').locator('.activity-transfer').count() == 5
                    assert group('Downloading 3').locator('.activity-transfer').count() == 3
                    assert page.evaluate('document.body.scrollWidth <= innerWidth'), width
                    assert page.locator('.ws-body').evaluate('e => e.scrollWidth <= e.clientWidth + 1'), width

            # The keyboard opens the flyout, reaches every problem and lands where its rows are.
            for label, href, titles in problems:
                opened('movies', '.download-trigger')
                trigger.focus()
                page.keyboard.press('Enter')
                link = flyout.get_by_role('link', name=label, exact=True)
                link.wait_for()
                flyout.locator('.download-line').first.wait_for()
                assert not flyout.get_by_text('Silver Coast').count()
                assert flyout.locator('.attention').count() == 3
                flyout.get_by_role('link', name='1 importing', exact=True).wait_for()
                for _ in range(12):
                    page.keyboard.press('Tab')
                    if link.evaluate('e => e === document.activeElement'):
                        break
                assert link.evaluate("e => e.matches(':focus-visible') && getComputedStyle(e).outlineStyle !== 'none'")
                page.keyboard.press('Enter')
                page.wait_for_function('href => location.hash === href', arg=href)
                listed = page.locator('.activity-list') if 'failed' in href else group('Needs attention 5')
                for title in titles:
                    listed.get_by_text(title, exact=True).wait_for()
                if 'failed' in href:
                    assert page.locator('.activity-transfer').count() == len(titles)
            opened('movies', '.download-trigger')
            trigger.focus()
            page.keyboard.press('Enter')
            flyout.get_by_role('link', name='1 importing', exact=True).wait_for()
            page.keyboard.press('Escape')
            assert not flyout.is_visible() and trigger.evaluate('e => e === document.activeElement')
            trigger.click()
            flyout.get_by_role('link', name='1 importing', exact=True).click()
            group('Ready to import 1').get_by_text('Old Mill', exact=True).wait_for()

            # The Failed badge counts what its link lists.
            tab = page.locator('.activity-nav').get_by_role('link', name='Failed')
            assert tab.inner_text().split() == ['Failed', '3'], tab.inner_text()
            tab.click()
            page.wait_for_function("document.querySelectorAll('.activity-transfer').length === 3")

            # Needs you opens an administrator's dashboard, so the header leaves its problems out.
            # Members have no such section: their header always counts them.
            opened('', '.home-shelf')
            trigger.wait_for()
            assert figures() == [('4', False)] + ([] if admin else [('5', True)]), figures()
            home = page.locator('.home').inner_text()
            for label, _, _ in problems:
                assert home.count(label) == 1, (label, home)
            assert panel.count() == (1 if admin else 0)
            if admin:
                assert panel.get_by_role('heading').text_content() == 'Needs you 5'

            # However the rows are arranged, a problem shows before any scrolling.
            for layout in (None, ['upcoming'], ['picks', 'tonight', 'recent', 'resume', 'upcoming']):
                page.evaluate('''([key, layout]) => layout ? localStorage.setItem(key, JSON.stringify(layout))
                    : localStorage.removeItem(key)''', ['hamster.home.' + ('u1' if admin else 'u2'), layout])
                for rows, moving in ((mixed, 4), (mixed[6:], 0)):
                    state.update(rows=rows)
                    for width in (320, 390, 768, 1050, 1280):
                        page.set_viewport_size(dict(width=width, height=844))
                        opened('', '.needs-you' if admin else '.download-trigger')
                        total = 5 if moving else 3
                        expected = ([(str(moving), False)] if moving else []) + ([] if admin else [(str(total), True)])
                        page.wait_for_function(
                            "n => document.querySelectorAll('.download-trigger > span').length === n", arg=len(expected))
                        assert figures() == expected, (admin, layout, width, figures())
                        seen = panel.get_by_role('heading') if admin else trigger.locator('[data-alert]')
                        assert seen.inner_text().split()[-1] == str(total)
                        box = seen.bounding_box()
                        assert 0 <= box['y'] and box['y'] + box['height'] <= 844, (admin, layout, width, box)
            state.update(rows=mixed)

        # Only moving: nothing is red. Only problems: no neutral zero beside them.
        state.update(admin=True, rows=mixed[:3])
        opened('movies', '.download-trigger')
        assert figures() == [('3', False)]
        assert trigger.get_attribute('aria-label') == 'Downloads: 3 in progress'
        state.update(rows=mixed[3:4])
        opened('movies', '.download-trigger')
        assert figures() == [('1', True)]
        assert trigger.get_attribute('aria-label') == 'Downloads: 0 in progress, 1 needs attention'
        trigger.click()
        flyout.get_by_text('Nothing downloading.', exact=True).wait_for()
        opened('', '.needs-you')
        assert panel.get_by_role('heading').text_content() == 'Needs you 1' and not trigger.count()

        # "Just finished" is no excuse for hours, and the row no longer says it.
        state.update(rows=[entry(12, 'Lantern', 'importing', stuck=True, **{'import': dict(code='settling', message=settling)})])
        for admin in (True, False):
            state.update(admin=admin)
            opened('movies', '.download-trigger')
            assert figures() == [('1', True)], (admin, figures())
            opened('tools/activity', '.activity-group')
            group('Needs attention 1').get_by_text('Lantern', exact=True).wait_for()
            assert page.locator('.activity-nav a').first.inner_text().split() == ['Queue', '1', 'needs', 'attention']
            assert not page.get_by_text(settling).count() and not page.get_by_role('heading', name='Ready to import').count()
        state.update(admin=True)

        # An unreachable client counts the same everywhere.
        state.update(rows=[], clients=[configured[1], configured[2]])
        opened('', '.needs-you')
        names = 'Basement, A torrent client with quite a long name'
        for width in (320, 1280):
            page.set_viewport_size(dict(width=width, height=844))
            opened('', '.needs-you')
            link = panel.get_by_role('link', name='2 unreachable download clients')
            assert link.get_attribute('href') == '#/tools/download-clients' and names in link.inner_text()
            assert link.locator('small').evaluate('e => e.scrollWidth <= e.clientWidth + 1'), width
            opened('movies', '.download-trigger')
            assert figures() == [('2', True)]
            trigger.click()
            flyout.get_by_text(names, exact=True).wait_for()
            # The settings page marks the affected clients themselves.
            flyout.get_by_role('link', name='2 unreachable download clients').click()
            rows = page.locator('.setting-row')
            rows.filter(has_text='Unreachable').first.wait_for()
            badges = rows.locator('> [data-enabled]')
            late = 'Unreachable at last sync'
            assert badges.all_inner_texts() == ['Enabled', late, late, 'Disabled']
            assert [is_red(e) for e in badges.all()] == [False, True, True, False]
            page.get_by_text('Unreachable at last sync · ' + names, exact=True).wait_for()
            assert page.evaluate('document.body.scrollWidth <= innerWidth'), width
        # Disabling one updates the warning and the header with the row, not at the next poll.
        rows.nth(1).click()
        editor = page.get_by_role('dialog', name='Edit client')
        editor.locator('[name=enabled]').uncheck()
        with page.expect_response('**/api/v1/activity/counts'):
            editor.get_by_role('button', name='Save').click()
        page.get_by_text('Unreachable at last sync · ' + configured[2]['name'], exact=True).wait_for()
        assert badges.all_inner_texts() == ['Enabled', 'Disabled', late, 'Disabled']
        assert figures() == [('1', True)], figures()

        # Nothing, or only routine failures: no figure at all.
        state.update(clients=[], rows=mixed[9:])
        opened('movies', '.movie')
        assert not trigger.count()
        opened('', '.home-shelf')
        assert not trigger.count() and not panel.count()
        opened('tools/activity', '.activity-clear')
        page.get_by_text('No active downloads', exact=True).wait_for()
        assert not page.locator('.activity-nav a').first.locator('span').count()
        assert not page.get_by_role('heading', name='Needs attention').count()
    finally:
        page.unroute('**/api/v1/**', mock)
        page.emulate_media(color_scheme=None)
        page.set_viewport_size(original)
