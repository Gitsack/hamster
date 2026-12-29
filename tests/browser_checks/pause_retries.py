from urllib.parse import parse_qs, urlsplit

BASE = 'http://127.0.0.1:43337/'


def simulate(page):
    """A library with one failed movie, one stalled episode and their retry pauses."""
    at = '2026-03-15T13:00:00Z'
    movie = dict(id='broken', title='Harbor.Lights.2024.1080p.WEB-ONE', status='failed', severity='error',
                 media=dict(movieId='harbor', movieTitle='Harbor Lights'), downloadClient='Basement',
                 errorMessage='Repair failed, not enough repair blocks', completedAt=at)
    episode = dict(id='slow', title='Silver.Coast.S01E02.1080p.WEB', status='downloading', progress=40,
                   stalled=True, idleSeconds=7300, stallHint='No peer is sending data.', episodeId='tide',
                   clientType='qbittorrent', downloadClient='Attic', createdAt=at,
                   media=dict(tvShowId='show', tvShowTitle='Silver Coast', seasonNumber=1,
                              episodeNumber=2, episodeTitle='Tide'))
    # A library in Manual retries nothing by itself, so there is nothing to pause.
    manual = dict(id='quiet', title='Old.Mill.2023.1080p', status='failed', severity='error', completedAt=at,
                  media=dict(movieId='mill', movieTitle='Old Mill'), downloadClient='Basement',
                  errorMessage='Repair failed, not enough repair blocks')
    titles = dict(harbor=('movies', 'harbor', 'Harbor Lights'), tide=('tvshows', 'show', 'Silver Coast · S01E02 · Tide'))
    library = ['Harbor Lights', 'Northern Pass', 'Paper Moons']
    state = dict(paused=[], archived=False, admin=True, calls=[], sending=False, run=None)

    def retries(item):
        if item not in state['paused']:
            return dict(paused=False)
        return dict(paused=True, at=at, by='Sam', running='Attic' if item == 'tide' else None)

    def mock(route):
        url, method = urlsplit(route.request.url), route.request.method
        path, params = url.path.removeprefix('/api/v1/'), parse_qs(url.query)
        body = route.request.post_data_json if method in ('POST', 'PUT') and route.request.post_data else None
        admin = state['admin']
        show = lambda row, item: dict(row, retries=retries(item)) if admin else row
        if path == 'me':
            data = dict(id='user', email='sam@example.test', fullName='Sam', isAdmin=admin)
        elif path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['movies', 'tv'])
        elif path == 'activity/counts':
            data = dict(active=1, importing=0, failed=1 if state['archived'] else 2, failedRoutine=0,
                        archived=int(state['archived']), stuckImporting=0, unmatchedPending=0, unreachable=[], stalled=1)
        elif path == 'queue':
            data = [show(episode, 'tide')]
        elif path == 'queue/history':
            rows = [manual] if state['archived'] else [show(movie, 'harbor'), manual]
            rows = rows if params['status'] == ['failed'] else []
            data = dict(data=rows, meta=dict(lastPage=1, currentPage=1, total=len(rows)))
        elif path == 'queue/clear-failed':
            state['calls'].append(('archive', body['ids']))
            state['archived'] = not body['restore']
            data = dict(count=len(body['ids']))
        elif path == 'automation/pauses':
            data = [dict(itemId=item, section=titles[item][0], parentId=titles[item][1],
                         title=titles[item][2], at=at, by='Sam') for item in state['paused']]
        elif path.startswith('automation/pauses/'):
            item = path.rsplit('/', 1)[1]
            state['calls'].append((method, item))
            if method == 'PUT':
                state['paused'].append(item)
                data = dict(paused=True, sending=state['sending'], running='Attic' if item == 'tide' else None)
            else:
                state['paused'].remove(item)
                data = dict(paused=False)
        elif path == 'automation/recovery':
            data = dict(stallMinutes=120, autoRetry=True, maxAttempts=3, delayMinutes=30)
        elif path == 'automation':
            mode = lambda k: dict(mode='automatic' if k in ('movies', 'tvshows') else 'manual', upgrades=False)
            data = dict(rules={k: mode(k) for k in ('movies', 'tvshows', 'albums', 'books')},
                        revision='r', paused=False, attempts=[])
        elif path == 'missing':
            data = dict(total=3, items=[
                dict(section='movies', id=t, itemId=t, title=t, subtitle='2024', art=None, groupId=t, groupTitle=t,
                     groupTotal=1, season=None, seasonTotal=1, downloading=False, search=None,
                     paused=(t == library[0]) if admin else None) for t in library])
        elif path == 'missing/search-all':
            if method == 'POST':
                state['run'] = dict(running=False, total=2, done=2, found=1, sent=1, paused=1, current=None, message=None)
            # The first answer comes while the run is still busy.
            data = dict(state['run'], running=True, done=1, current=library[2]) if method == 'POST' else state['run']
        elif path == 'movies':
            row = route.fetch().json()[0]
            data = [dict(row, id=f'00000000-0000-0000-0000-00000000d{n:03}', title=t, name=t, hasFile=False,
                         requested=True, monitored=True) for n, t in enumerate(library)]
        elif path.startswith('movies/') and path.endswith('/search'):
            n = int(path.split('/')[1][-3:])
            state['calls'].append((n, body))
            if n == 0 and body.get('skipPaused'):
                data = dict(found=False, grabbed=False, paused=True, message='Skipped')
            else:
                name = library[n].replace(' ', '.') + '.2024.1080p.WEB'
                data = dict(found=True, confirmToken=f't{n}', profile='HD', client=dict(name='Basement'), skippedIndexers=[],
                            release=dict(title=name, score=90, indexer='Source', quality=dict(name='Web 1080p')))
        else:
            return route.fallback()
        route.fulfill(json=data)

    page.route('**/api/v1/**', mock)
    return state


def check_pause_retries(page):
    """One title's automatic retries stop, stay stopped once archived, and start again."""
    state = simulate(page)
    row = lambda title: page.locator('.activity-transfer').filter(has_text=title)
    button = lambda name: page.get_by_role('button', name=name, exact=True)

    def fits():
        for scheme in ('light', 'dark'):
            page.emulate_media(color_scheme=scheme)
            for width in (1280, 768, 390, 320):
                page.set_viewport_size(dict(width=width, height=844))
                assert page.evaluate('document.documentElement.scrollWidth<=innerWidth'), (page.url, width)
                assert page.locator('.ws-body').evaluate('el=>el.scrollWidth<=el.clientWidth+1'), (page.url, width)
                clipped = page.locator('.activity-fix button, .activity-retries button, .automation-paused button')
                assert clipped.evaluate_all('els=>els.every(e=>e.scrollWidth<=e.clientWidth+1)'), (page.url, width)
        page.emulate_media(color_scheme=None)

    page.goto(BASE + '?qa=pause#/tools/activity')
    pause = button('Pause retries · Harbor Lights')
    pause.wait_for()
    row('Old Mill').wait_for()
    assert not row('Old Mill').get_by_text('Pause retries').count()
    fits()

    # By keyboard. The focus lands on the result, because the pressed button is gone.
    page.set_viewport_size(dict(width=1280, height=844))
    pause.focus()
    page.keyboard.press('Enter')
    said = 'Automatic retries paused for Harbor Lights. Other titles continue.'
    page.get_by_role('status').get_by_text(said, exact=True).wait_for()
    page.wait_for_function("document.activeElement.textContent.startsWith('Automatic retries paused')")
    row('Harbor Lights').get_by_text('Automatic retries paused').wait_for()
    # Choosing by hand is still offered, and the other title is untouched.
    assert row('Harbor Lights').locator('.activity-swap').is_enabled()
    assert button('Pause retries · Harbor Lights').count() == 0
    # One episode, and its running job is named.
    page.locator('.activity-transfer').filter(has_text='Silver Coast').get_by_text('Pause retries').click()
    page.get_by_role('status').get_by_text('Its download in Attic keeps running. Other episodes and titles continue.').wait_for()
    assert state['calls'] == [('PUT', 'harbor'), ('PUT', 'tide')], state['calls']
    fits()

    # Resume, then pause again while a release is on its way.
    page.set_viewport_size(dict(width=390, height=844))
    row('Harbor Lights').get_by_text('Resume retries').click()
    page.get_by_role('status').get_by_text('Automatic retries resumed for Harbor Lights.').wait_for()
    state['sending'] = True
    pause.click()
    page.get_by_role('status').get_by_text('One release was already being sent and can still arrive.').wait_for()

    # Once archived, Automation is the place to resume.
    row('Harbor Lights').get_by_role('button', name='Archive').click()
    page.get_by_role('status').get_by_text('Automatic retries stay paused. Resume them in Automation.').wait_for()
    assert state['calls'][-1] == ('archive', ['broken']), state['calls']
    page.goto(BASE + '?qa=pause-list#/tools/automation')
    listed = page.get_by_role('region', name='Paused retries')
    listed.get_by_role('link', name='Harbor Lights').wait_for()
    listed.get_by_role('link', name='Silver Coast · S01E02 · Tide').wait_for()
    fits()
    button('Resume retries · Harbor Lights').click()
    listed.get_by_role('status').get_by_text('Automatic retries resumed for Harbor Lights.').wait_for()
    assert state['paused'] == ['tide'] and state['calls'][-1] == ('DELETE', 'harbor')

    # Bulk searches count what they leave out.
    state['paused'] = ['harbor']
    page.goto(BASE + '?qa=pause-missing#/tools/missing')
    page.get_by_text('Automatic retries paused · Not searched yet').wait_for()
    page.get_by_role('button', name='Search all').click()
    page.get_by_text('1 skipped, retries paused').wait_for()
    fits()
    page.goto(BASE + '?qa=pause-bulk#/movies')
    page.locator('.movie').nth(2).wait_for()
    button('Select').click()
    page.get_by_role('button', name='Select all 3').click()
    state['calls'].clear()
    page.get_by_role('button', name='Find matches').click()
    sheet = page.get_by_role('dialog', name='Find matches')
    sheet.get_by_text('Checked 2. Skipped 1 with paused retries.').wait_for()
    for width in (1280, 390, 320):
        page.set_viewport_size(dict(width=width, height=844))
        assert sheet.evaluate('el=>el.scrollWidth<=el.clientWidth'), width
    assert state['calls'] == [(n, dict(skipPaused=True)) for n in range(3)], state['calls']
    # One title chosen by hand is checked after all.
    sheet.get_by_role('button', name='Check Harbor Lights anyway').click()
    sheet.get_by_role('button', name='Download match for Harbor Lights').wait_for()
    assert state['calls'][-1] == (0, {}), state['calls']

    # Members see neither the action nor who paused.
    state.update(admin=False, archived=False, paused=['harbor'])
    page.goto(BASE + '?qa=pause-member#/tools/activity')
    row('Silver Coast').wait_for()
    assert not page.get_by_text('Pause retries').count() and not page.get_by_text('Resume retries').count()
    assert not page.locator('.activity-retries').count()
