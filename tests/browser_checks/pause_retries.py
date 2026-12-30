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


def taps(page):
    """The same way with a finger: every control on it is 44px and none covers another."""
    measure = '''els => els.map(e => {
        e.scrollIntoView({block: 'center'})
        const r = e.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2
        const hit = (x, y) => e.contains(document.elementFromPoint(x, y))
        const reach = (dx, dy) => { let n = 0; while (n < 400 && hit(x + dx * (n + 1), y + dy * (n + 1))) n++; return n }
        return {name: e.ariaLabel || e.innerText, width: reach(-1, 0) + reach(1, 0) + 1, height: reach(0, -1) + reach(0, 1) + 1,
            covered: ![[r.left + 2, y], [r.right - 2, y], [x, r.top + 2], [x, r.bottom - 2]].every(p => hit(...p))}
    })'''
    storage = page.context.storage_state()
    for width in (320, 390, 820):
        context = page.context.browser.new_context(storage_state=storage, viewport=dict(width=width, height=844),
                                                   has_touch=True, is_mobile=True)
        phone = context.new_page()
        phone.set_default_timeout(12000)
        state = simulate(phone)
        state['paused'] = ['harbor', 'tide']

        def big(selector, count):
            found = phone.locator(selector).evaluate_all(measure)
            assert len(found) == count, (width, selector, found)
            for control in found:
                assert control['width'] >= 44 and control['height'] >= 44 and not control['covered'], (width, control)
            assert phone.evaluate('document.documentElement.scrollWidth <= innerWidth'), (width, selector)

        def tap(locator, edge):
            locator.evaluate("e => e.scrollIntoView({block: 'center'})")
            box = locator.bounding_box()
            phone.touchscreen.tap(box['x'] + box['width'] / 2, box['y'] + (1 if edge == 'top' else box['height'] - 1))

        phone.goto(BASE + f'?qa=pause-tap-{width}#/tools/activity')
        phone.locator('.activity-retries').nth(1).wait_for()
        big('.activity-retries button', 2)
        phone.locator('.activity-transfer').filter(has_text='Harbor Lights').get_by_role('button', name='Archive').tap()
        phone.locator('.activity-pauses').wait_for()
        big('.activity-pauses', 1)
        tap(phone.locator('.activity-pauses'), 'bottom')
        listed = phone.get_by_role('region', name='Paused retries')
        listed.wait_for()
        big('.automation-paused .automation-decision :is(a, button)', 4)
        tap(listed.get_by_role('button', name='Resume retries · Harbor Lights'), 'bottom')
        listed.get_by_text('Automatic retries resumed for Harbor Lights.').wait_for()
        # The next one can be resumed once the list is refreshed, which ends with the focus on the result.
        phone.wait_for_function("document.activeElement.textContent.startsWith('Automatic retries resumed for Harbor Lights')")
        tap(listed.get_by_role('button', name='Resume retries · Silver Coast'), 'top')
        listed.get_by_text('Automatic retries resumed for Silver Coast').wait_for()
        assert state['calls'] == [('archive', ['broken']), ('DELETE', 'harbor'), ('DELETE', 'tide')], state['calls']
        context.close()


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
    notice = row('Harbor Lights').locator('.activity-retries p')
    notice.wait_for()
    assert notice.inner_text().startswith(
        'Automatic retries stay paused until you resume. You can still choose a release. Paused by Sam, '), notice.inner_text()
    # Choosing by hand is still offered, and the other title is untouched.
    assert row('Harbor Lights').get_by_text('Choose a release', exact=True).is_enabled()
    assert row('Harbor Lights').locator('.activity-swap').is_enabled()
    assert button('Pause retries · Harbor Lights').count() == 0
    # One episode, and its running job is named.
    page.locator('.activity-transfer').filter(has_text='Silver Coast').get_by_text('Pause retries').click()
    page.get_by_role('status').get_by_text('This does not change its download in Attic. Other and future episodes are not affected.').wait_for()
    assert state['calls'] == [('PUT', 'harbor'), ('PUT', 'tide')], state['calls']
    fits()
    # The download is stalled, so nothing may sound as if it moved. The notice has the row's
    # whole width instead of the title's column.
    stalled = page.locator('.activity-transfer').filter(has_text='Silver Coast')
    stalled.get_by_text('No progress for 2 hours. No peer is sending data.').wait_for()
    assert 'running' not in stalled.inner_text() and 'continue' not in stalled.inner_text()
    # It keeps its place in the queue, so its row offers a replacement and no choice of release.
    said = stalled.locator('.activity-retries p').inner_text()
    assert said.startswith('Automatic retries stay paused until you resume. You can still block this one and try another. '
                           'That stops it in Attic, even if no other release is found. Paused for S01E02 by Sam, '), said
    # The pause leaves the download alone, but blocking does not. Nothing here may suggest otherwise.
    assert said.endswith('Other and future episodes are not affected.') and 'does not change' not in said, said
    assert 'hoose a release' not in stalled.inner_text() and stalled.locator('.activity-swap').is_enabled()
    for width, most in ((1280, 40), (1024, 60)):
        page.set_viewport_size(dict(width=width, height=844))
        for title in ('Silver Coast', 'Harbor Lights'):
            line = row(title).bounding_box()
            notice = row(title).locator('.activity-retries')
            assert notice.bounding_box()['width'] > line['width'] - 110, (width, title)
            assert notice.locator('p').evaluate('e => e.getBoundingClientRect().height') < most, (width, title)

    # Resume, then pause again while a release is on its way.
    page.set_viewport_size(dict(width=390, height=844))
    row('Harbor Lights').get_by_text('Resume retries').click()
    page.get_by_role('status').get_by_text('Automatic retries resumed for Harbor Lights.').wait_for()
    state['sending'] = True
    pause.click()
    page.get_by_role('status').get_by_text('One release was already being sent and can still arrive.').wait_for()

    # Once archived, Automation is the place to resume.
    # The keyboard gets there without searching for it.
    focused = 'document.activeElement.textContent.startsWith'
    # Pausing ends when the refreshed list is in and the focus is on the result, which can be well
    # after the result shows. Until then Archive is disabled and cannot take the focus.
    page.wait_for_function(focused + "('Automatic retries paused')")
    archive = row('Harbor Lights').get_by_role('button', name='Archive')
    assert archive.is_enabled()
    archive.focus()
    page.keyboard.press('Enter')
    page.get_by_role('status').get_by_text('Archived 1 failure. Automatic retries stay paused.').wait_for()
    assert state['calls'][-1] == ('archive', ['broken']), state['calls']
    page.wait_for_function(focused + "('Archived 1 failure')")
    page.keyboard.press('Tab')
    assert page.evaluate(focused + "('Paused retries')")
    page.keyboard.press('Enter')
    listed = page.get_by_role('region', name='Paused retries')
    listed.get_by_role('link', name='Harbor Lights').wait_for()
    listed.get_by_role('link', name='Silver Coast · S01E02 · Tide').wait_for()
    page.wait_for_function("document.activeElement.ariaLabel === 'Paused retries'")
    assert listed.evaluate('e => { const r = e.getBoundingClientRect(); return r.top >= 0 && r.top < innerHeight }')
    # Title and button of the other row, then this one.
    for _ in range(4):
        page.keyboard.press('Tab')
    assert page.evaluate("document.activeElement.ariaLabel === 'Resume retries · Harbor Lights'")
    page.keyboard.press('Enter')
    listed.get_by_role('status').get_by_text('Automatic retries resumed for Harbor Lights.').wait_for()
    page.wait_for_function(focused + "('Automatic retries resumed')")
    fits()
    assert state['paused'] == ['tide'] and state['calls'][-1] == ('DELETE', 'harbor')

    # Archiving something that is not paused offers no such link.
    page.goto(BASE + '?qa=pause-other#/tools/activity/failed')
    row('Old Mill').get_by_role('button', name='Archive').click()
    page.get_by_text('Archived 1 failure.', exact=True).wait_for()
    assert not page.locator('.activity-pauses').count()
    taps(page)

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
