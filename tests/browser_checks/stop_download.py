from urllib.parse import urlsplit

from browser_checks.pause_retries import BASE, simulate

EPISODE = dict(tvShowId='show', tvShowTitle='Silver Coast', seasonNumber=1, episodeNumber=2, episodeTitle='Tide')
GONE = 'Release blocked and removed from Attic. '
SILENT = GONE + 'No indexer answered, so nothing was sent. Check your indexers, then look again.'
WAITS = ' Hamster will not try again by itself while retries are paused.'


def stall(page, retries, **changes):
    """One stalled download. The test answers each replacement itself."""
    simulate(page)
    row = dict(id='slow', title='Silver.Coast.S01E02.1080p.WEB', status='downloading', progress=40, stalled=True,
               idleSeconds=7300, stallHint='No peer is sending data.', episodeId='tide', clientType='qbittorrent',
               downloadClient='Attic', createdAt='2026-03-15T10:00:00Z', media=EPISODE, retries=retries)
    state = dict(row=dict(row, **changes), posts=[], other=[])

    def mock(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        row, failed = state['row'], 'failed' in route.request.url
        if path.endswith('/replace'):
            state['posts'].append(route)
            return None
        if route.request.method != 'GET':
            state['other'].append(path)
        if path == 'queue':
            return route.fulfill(json=[row] if row and row['stalled'] else [])
        if path == 'queue/history':
            rows = [row] if row and failed and not row['stalled'] else []
            return route.fulfill(json=dict(data=rows, meta=dict(lastPage=1, currentPage=1, total=len(rows))))
        if path == 'activity/counts':
            stalled = int(bool(row and row['stalled']))
            return route.fulfill(json=dict(active=stalled, importing=0, failed=int(bool(row)) - stalled, failedRoutine=0,
                                           archived=0, stuckImporting=0, unmatchedPending=0, unreachable=[], stalled=stalled))
        return route.fallback()

    page.route('**/api/v1/**', mock)
    return state


def answer(state, outcome, message):
    """The job is gone. Only a release that was sent takes the row with it."""
    if state['row']['retries']:
        state['row']['retries'] = dict(state['row']['retries'], running=None)
    state['row'] = None if outcome == 'grabbed' else dict(
        state['row'], status='failed', stalled=False, severity='error', errorMessage='Stalled: no progress for 2 hours.',
        recovery=dict(outcome=outcome, message=message))
    state['posts'][-1].fulfill(json=dict(outcome=outcome, message=message, release=None))


def check_stop_download(page):
    """A stalled download is stopped only after a yes, once, and a failed search can be repeated."""
    swap = page.locator('.activity-swap')
    sheet = page.get_by_role('dialog', name='Stop this download?')
    cancel = sheet.get_by_role('button', name='Cancel')
    paused = dict(paused=True, at='2026-03-15T13:00:00Z', by='Sam', running='Attic')
    visit = iter(range(99))

    def load(retries, **changes):
        state = stall(page, retries, **changes)
        page.goto(BASE + f'?qa=stop-{next(visit)}#/tools/activity')
        swap.wait_for()
        return state

    def focused(locator):
        handle = locator.element_handle()
        page.wait_for_function('e => document.activeElement === e', arg=handle)

    kept = 'This stops the stalled download in Attic and blocks its release. Files already downloaded are kept.'
    once = 'Hamster then looks for another release once. If it finds none, you will have no replacement.'
    alone = 'It is not linked to a single title, so Hamster will not look for another release.'
    cases = [
        (paused, {}, 'Silver Coast', kept, once + ' Automatic retries stay paused.', 'Block and try another'),
        (dict(paused=False), {}, 'Silver Coast', kept, once + ' Automatic retries stay on.', 'Block and try another'),
        # Whether anything retries this one is not known here, so nothing is said about it.
        (None, {}, 'Silver Coast', kept, once, 'Block and try another'),
        (None, dict(episodeId=None, media=None, downloadClient=None), 'Silver.Coast.S01E02.1080p.WEB',
         kept.replace('Attic', 'its download client'), alone, 'Block release'),
    ]
    for retries, changes, title, first, second, action in cases:
        state = load(retries, **changes)
        for leave in ('Escape', 'Enter', 'click'):
            swap.focus()
            page.keyboard.press('Enter')
            sheet.wait_for()
            focused(cancel)
            assert title in sheet.locator('strong').inner_text(), title
            assert sheet.locator('p').all_inner_texts() == [first, second], sheet.inner_text()
            assert sheet.get_by_role('button').all_inner_texts() == ['Cancel', action]
            cancel.click() if leave == 'click' else page.keyboard.press(leave)
            sheet.wait_for(state='detached')
            focused(swap)
        assert not state['posts'] and not state['other'], state
        assert swap.is_enabled() and swap.inner_text() == action

        # Two presses in the same moment stop it once.
        swap.click()
        sheet.get_by_role('button', name=action).evaluate('e => { e.click(); e.click() }')
        sheet.wait_for(state='detached')
        page.get_by_text('Looking for another…').wait_for()
        page.wait_for_timeout(100)
        assert len(state['posts']) == 1 and not state['other'], state
        why = GONE + 'The indexers offer no other release. You can choose a release yourself or look again later.'
        answer(state, 'none', why)
        said = why + (WAITS if retries and retries['paused'] else '')
        page.get_by_role('status').get_by_text(said, exact=True).wait_for()
        page.wait_for_function("document.activeElement.textContent.startsWith('Release blocked')")
        # The explanation repeats the action only when the search itself failed.
        assert not page.locator('.activity-result, .activity-heading').get_by_text('Look again', exact=True).count()

    # No indexer answered. Both buttons are the same action, so together they send once.
    state = load(paused)
    swap.click()
    sheet.get_by_role('button', name='Block and try another').click()
    page.get_by_text('Looking for another…').wait_for()
    answer(state, 'unavailable', SILENT)
    page.get_by_role('status').get_by_text(SILENT + WAITS, exact=True).wait_for()
    page.wait_for_function("document.activeElement.textContent.startsWith('Release blocked')")
    again = page.locator('.activity-heading').get_by_role('button', name='Look again · Silver Coast')
    for scheme in ('light', 'dark'):
        page.emulate_media(color_scheme=scheme)
        for width in (1280, 390, 320):
            page.set_viewport_size(dict(width=width, height=844))
            assert again.is_visible() and page.evaluate('document.documentElement.scrollWidth <= innerWidth'), width
    page.emulate_media(color_scheme=None)
    page.wait_for_function("!document.querySelector('.activity-swap').disabled")
    page.keyboard.press('Tab')
    focused(again)
    page.evaluate('''() => {
        const row = document.querySelector('.activity-swap')
        document.activeElement.click()
        row.click()
    }''')
    page.get_by_text('Looking for another…').wait_for()
    page.wait_for_timeout(100)
    # It already stopped, so nobody is asked again.
    assert len(state['posts']) == 2 and not page.get_by_role('dialog').count(), state
    # Still down: the action stays. The row goes first this time.
    answer(state, 'unavailable', SILENT)
    again.wait_for()
    page.wait_for_function("!document.querySelector('.activity-swap').disabled")
    page.evaluate('''() => {
        const again = document.querySelector('[role=status] + .transfer-actions button')
        document.querySelector('.activity-swap').click()
        again.click()
    }''')
    page.get_by_text('Looking for another…').wait_for()
    page.wait_for_timeout(100)
    assert len(state['posts']) == 3, state
    sent = GONE.replace(' and removed from Attic', '') + 'Now getting Silver.Coast.S01E02.1080p.WEB-TWO.'
    answer(state, 'grabbed', sent)
    page.get_by_role('status').get_by_text(sent + ' Automatic retries stay paused.', exact=True).wait_for()
    assert not again.count() and not state['other'], state

    # It recovered while the question was open: nothing is left to stop.
    state = load(paused)
    swap.click()
    sheet.wait_for()
    state['row'] = None
    changed = page.get_by_role('dialog', name='No longer stalled')
    changed.get_by_text('This download changed in the meantime. Nothing was stopped.').wait_for(timeout=40000)
    assert changed.get_by_role('button').all_inner_texts() == ['Close']
    changed.get_by_role('button').click()
    changed.wait_for(state='detached')
    assert not state['posts']

    # On a phone everything fits and is big enough for a finger.
    context = page.context.browser.new_context(storage_state=page.context.storage_state(), has_touch=True,
                                               is_mobile=True, viewport=dict(width=320, height=568))
    phone = context.new_page()
    phone.set_default_timeout(12000)
    state = stall(phone, paused)
    phone.goto(BASE + '?qa=stop-phone#/tools/activity')
    phone.locator('.activity-swap').tap()
    dialog = phone.get_by_role('dialog', name='Stop this download?')
    dialog.wait_for()
    for scheme in ('light', 'dark'):
        phone.emulate_media(color_scheme=scheme)
        box = dialog.bounding_box()
        assert box['x'] >= 0 and box['x'] + box['width'] <= 320 and box['y'] >= 0 and box['y'] + box['height'] <= 568, box
        assert dialog.evaluate('e => e.scrollWidth <= e.clientWidth && e.scrollHeight <= e.clientHeight')
    for button in dialog.get_by_role('button').all():
        assert button.bounding_box()['height'] >= 44, button.inner_text()
    dialog.get_by_role('button', name='Block and try another').tap()
    phone.get_by_text('Looking for another…').wait_for()
    answer(state, 'unavailable', SILENT)
    again = phone.locator('.activity-again')
    again.wait_for()
    assert again.bounding_box()['height'] >= 44 and phone.evaluate('document.documentElement.scrollWidth <= innerWidth')
    phone.wait_for_function("!document.querySelector('.activity-again').disabled")
    again.tap()
    phone.get_by_text('Looking for another…').wait_for()
    assert len(state['posts']) == 2, state
    answer(state, 'none', GONE)
    context.close()
