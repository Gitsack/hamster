def check_replace_download(page):
    """Failed and stalled downloads say why and can be replaced. A stalled one asks first."""
    from urllib.parse import parse_qs, urlsplit

    base = 'http://127.0.0.1:43337/?qa=replace'
    release = 'Harbor.Lights.2024.1080p.WEB-ONE'
    other = 'Harbor.Lights.2024.1080p.WEB-TWO'
    movie = dict(movieId='movie', movieTitle='Harbor Lights')
    failed = dict(id='broken', title=release, status='failed', severity='error', media=movie,
                  errorMessage='Repair failed, not enough repair blocks',
                  downloadClient='Basement', completedAt='2026-03-15T13:00:00Z')
    stalled = dict(id='slow', title='Silver.Coast.S01E02.1080p.WEB', status='downloading',
                   progress=40, stalled=True, idleSeconds=7300, stallHint='No peer is sending data.',
                   episodeId='ep', clientType='qbittorrent', downloadClient='Attic',
                   media=dict(tvShowId='show', tvShowTitle='Silver Coast', seasonNumber=1,
                              episodeNumber=2, episodeTitle='Tide'),
                   createdAt='2026-03-15T10:00:00Z')
    moving = dict(id='fine', title='Old.Mill.2023.1080p', status='downloading', progress=71,
                  clientType='sabnzbd', downloadClient='Basement', media=dict(movieId='m2', movieTitle='Old Mill'))
    state = dict(failures=[failed], queue=[stalled, moving], admin=True, posts=[], held=[])
    recovery = dict(stallMinutes=120, autoRetry=False, maxAttempts=3, delayMinutes=30)
    saved = []

    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        params = parse_qs(url.query)
        if path == 'me' and not state['admin']:
            return route.fulfill(json=dict(id='member', email='sam@example.test', fullName='Sam', isAdmin=False))
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=True, media=['movies', 'tv']))
        if path == 'activity/counts':
            return route.fulfill(json=dict(
                active=len(state['queue']), importing=0, failed=len(state['failures']), failedRoutine=0,
                archived=0, stuckImporting=0, unmatchedPending=0, unreachable=[],
                stalled=sum(1 for row in state['queue'] if row.get('stalled'))))
        if path == 'queue':
            return route.fulfill(json=state['queue'])
        if path == 'queue/history':
            rows = state['failures'] if params['status'] == ['failed'] else []
            return route.fulfill(json=dict(data=rows, meta=dict(lastPage=1, currentPage=1, total=len(rows))))
        if path.endswith('/replace'):
            state['posts'].append(path)
            state['held'].append(route)
            return None
        if path == 'automation/recovery':
            if route.request.method == 'PUT':
                saved.append(route.request.post_data_json)
                recovery.update(saved[-1])
            return route.fulfill(json=recovery)
        if path == 'automation':
            manual = dict(mode='manual', upgrades=False)
            return route.fulfill(json=dict(rules={k: manual for k in ('movies', 'tvshows', 'albums', 'books')},
                                           revision='r', paused=False, attempts=[]))
        if path == 'history':
            return route.fulfill(json=dict(data=[
                dict(id='h1', eventType='grabbed', sourceTitle=other, media=movie, createdAt='2026-03-15T14:00:00Z',
                     data=dict(indexer='Source', replaces=release, reason='Repair failed', automatic=True)),
                dict(id='h2', eventType='download_failed', sourceTitle=release, media=movie,
                     createdAt='2026-03-15T13:30:00Z', data=dict(retry=True, automatic=True),
                     errorMessage='Release blocked. The indexers offer no other release.')]))
        return route.fallback()

    def fits():
        assert page.evaluate('document.documentElement.scrollWidth<=innerWidth'), page.url
        assert page.locator('.ws-body').evaluate('el=>el.scrollWidth<=el.clientWidth+1'), page.url

    def row(title):
        return page.locator('.activity-transfer').filter(has_text=title)

    page.route('**/api/v1/**', mock)
    try:
        page.goto(base + '#/tools/activity')
        attention = page.locator('.activity-group').filter(has=page.get_by_role('heading', name='Needs attention'))
        attention.get_by_text('No progress for 2 hours. No peer is sending data.', exact=True).wait_for()
        attention.get_by_text('Repair failed, not enough repair blocks', exact=True).wait_for()
        # A stalled transfer shows once, and a moving one has nothing to fix.
        assert row('Silver Coast').count() == 1
        assert not row('Old Mill').locator('.activity-fix').count()
        for scheme in ('light', 'dark'):
            page.emulate_media(color_scheme=scheme)
            for width in (1280, 768, 390, 320):
                page.set_viewport_size(dict(width=width, height=844))
                assert row('Harbor Lights').locator('.activity-swap').is_visible()
                fits()
        page.emulate_media(color_scheme=None)

        # Keyboard, then a second press while the first one runs.
        button = row('Harbor Lights').locator('.activity-swap')
        assert button.get_attribute('aria-label') == 'Block and try another · Harbor Lights'
        button.focus()
        page.keyboard.press('Enter')
        page.keyboard.press('Enter')
        page.get_by_text('Looking for another…').wait_for()
        assert button.is_disabled() and row('Silver Coast').locator('.activity-swap').is_disabled()
        message = 'Release blocked and removed from Basement. Now getting ' + other + '.'
        state['failures'] = []
        state['held'].pop().fulfill(json=dict(outcome='grabbed', message=message, release=dict(title=other)))
        page.get_by_role('status').get_by_text(message, exact=True).wait_for()
        assert state['posts'] == ['queue/broken/replace'], state['posts']
        row('Harbor Lights').wait_for(state='detached')
        page.wait_for_function("document.activeElement.textContent.startsWith('Release blocked')")
        fits()

        # Nothing else qualifies: the row stays, says so and offers a manual choice.
        why = 'Release blocked and removed from Attic. The indexers offer no other release.'
        row('Silver Coast').locator('.activity-swap').click()
        page.get_by_role('dialog').get_by_role('button', name='Block and try another').click()
        page.get_by_text('Looking for another…').wait_for()
        state['queue'] = [moving]
        state['failures'] = [dict(stalled, status='failed', stalled=False, severity='error',
                                  errorMessage='Stalled: no progress for 2 hours.',
                                  recovery=dict(outcome='none', message=why))]
        state['held'].pop().fulfill(json=dict(outcome='none', message=why, release=None))
        page.get_by_role('status').get_by_text(why, exact=True).wait_for()
        line = row('Silver Coast')
        line.locator('.activity-outcome').get_by_text(why, exact=True).wait_for()
        assert line.locator('.activity-swap').inner_text() == 'Look again'
        line.get_by_role('button', name='Search again for').wait_for()
        fits()

        # An uncertain handoff may have worked, so a second copy needs a yes.
        asked = []
        unsure = 'Release blocked and removed from Attic. The replacement is uncertain: Handoff unconfirmed.'
        state['failures'] = [dict(state['failures'][0], recovery=dict(outcome='unconfirmed', message=unsure))]
        page.reload()
        line.get_by_text(unsure, exact=True).wait_for()
        count = len(state['posts'])
        page.once('dialog', lambda dialog: (asked.append(dialog.message), dialog.dismiss()))
        line.locator('.activity-swap').click()
        assert len(asked) == 1 and 'may already be in your download client' in asked[0], asked
        assert len(state['posts']) == count

        # An automatic attempt that the client did not confirm blocked nothing yet.
        kept = 'Attic did not confirm that this download stopped, so no other release was started. Check it there.'
        state['failures'] = [dict(state['failures'][0], recovery=dict(outcome='kept', message=kept))]
        page.reload()
        line.get_by_text(kept, exact=True).wait_for()
        assert line.locator('.activity-swap').inner_text() == 'Block and try another'
        fits()

        page.goto(base + '#/tools/activity/history')
        page.get_by_text('Automatic retry. Replaces ' + release + ': Repair failed', exact=True).wait_for()
        page.get_by_text('Not replaced', exact=True).wait_for()
        fits()

        # Automatic retries are off until someone switches them on.
        page.goto(base + '#/tools/automation')
        auto = page.get_by_label('Block and try another release automatically')
        auto.wait_for()
        assert not auto.is_checked()
        assert not page.get_by_label('Attempts per title in 30 days').count()
        auto.check()
        page.get_by_label('Attempts per title in 30 days').select_option('2')
        page.get_by_label('Mark as stalled after no progress for').select_option('360')
        fits()
        page.get_by_role('button', name='Save', exact=True).click()
        page.get_by_text('Settings for failed downloads saved.', exact=True).wait_for()
        assert saved == [dict(stallMinutes=360, autoRetry=True, maxAttempts=2, delayMinutes=30)], saved

        # A member learns that it is stuck, without the client's words or the action.
        state.update(admin=False, failures=[], queue=[dict(id='slow', title='Silver Coast', status='downloading',
            progress=40, stalled=True, idleSeconds=7300, media=stalled['media'])])
        page.goto('http://127.0.0.1:43337/?qa=replace-member#/tools/activity')
        page.get_by_text('This download is not moving. An administrator can try another release.', exact=True).wait_for()
        assert not page.locator('.activity-fix').count()
    finally:
        page.unroute('**/api/v1/**', mock)
