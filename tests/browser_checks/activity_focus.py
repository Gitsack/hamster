BASE = 'http://127.0.0.1:43337/?qa=activity-focus'
EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/queue/broken/replace', 502)] * 4


def check_activity_focus(page):
    """A slow Activity result is announced, but never takes focus from where someone went."""
    from urllib.parse import urlsplit

    failed = dict(id='broken', title='Harbor.Lights.2024.1080p.WEB-ONE', status='failed',
                  severity='error', media=dict(movieId='movie', movieTitle='Harbor Lights'),
                  errorMessage='Repair failed', downloadClient='Basement',
                  completedAt='2026-03-15T13:00:00Z')
    moving = [dict(id=id, title=title.replace(' ', '.') + '.2023.1080p', status='downloading',
                   progress=71, clientType='sabnzbd', downloadClient='Basement',
                   media=dict(movieId=id, movieTitle=title))
              for id, title in (('mill', 'Old Mill'), ('coast', 'Silver Coast'))]
    ready = [dict(id='ready' + str(n), title=title.replace(' ', '.') + '.2022.1080p', status='importing', progress=100,
                  media=dict(movieId='ready' + str(n), movieTitle=title), completedAt='2026-03-15T13:00:00Z')
             for n, title in enumerate(('Night Train', 'Lantern'))]
    good = 'Release blocked and removed from Basement. Now getting another one.'
    bad = 'Basement did not answer.'
    state = dict(failures=[failed], slow=False, moving=moving, ready=[])
    replies, refreshes = [], []

    def answer(route, path):
        if path == 'queue':
            return route.fulfill(json=state['moving'])
        rows = (state['failures'] if 'status=failed' in route.request.url
                else state['ready'] if 'status=importing' in route.request.url else [])
        route.fulfill(json=dict(data=rows, meta=dict(lastPage=1, currentPage=1, total=len(rows))))

    def mock(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=True, media=['movies', 'tv']))
        if path == 'activity/counts':
            return route.fulfill(json=dict(
                active=2, importing=len(state['ready']), failed=len(state['failures']), failedRoutine=0, archived=0,
                stuckImporting=0, unmatchedPending=0, unreachable=[], stalled=0))
        if path.endswith(('/replace', '/import')):
            replies.append(route)
            return None
        if path in ('queue', 'queue/history'):
            if state['slow']:
                refreshes.append((route, path))
                return None
            return answer(route, path)
        return route.fallback()

    outcome = page.locator('.activity-panel [tabindex="-1"]').filter(
        has=page.get_by_role('button', name='Dismiss'))
    sync = page.get_by_role('button', name='Sync clients')
    # The other row: it stays through every refresh and has something Enter toggles.
    source = page.locator('.activity-transfer').filter(has_text='Silver Coast').get_by_role('button', name='Details')

    def focused(locator):
        return locator.evaluate('el => el === document.activeElement')

    def begin(view=''):
        """Press "Block and try another" from the keyboard. Its result and refresh stay out."""
        state.update(failures=[failed], slow=False)
        page.goto('about:blank')
        page.goto(BASE + '#/tools/activity' + view)
        button = page.get_by_role('button', name='Block and try another · Harbor Lights')
        button.focus()
        state['slow'] = True
        page.keyboard.press('Enter')
        page.get_by_text('Looking for another…').wait_for()

    def reply(ok):
        if ok:
            state['failures'] = []
            replies.pop().fulfill(json=dict(outcome='grabbed', message=good, release=None))
        else:
            replies.pop().fulfill(status=502, json=dict(error=bad))
        assert not replies

    def announced(ok):
        page.get_by_role('status' if ok else 'alert').get_by_text(good if ok else bad, exact=True).wait_for()

    def refresh():
        state['slow'] = False
        while refreshes:
            answer(*refreshes.pop())

    def settle():
        page.wait_for_function('''() => !document.querySelector('.activity-spin')''')
        page.evaluate('() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))')

    def tab_to(locator):
        for _ in range(60):
            page.keyboard.press('Tab')
            if focused(locator):
                return
        raise AssertionError('Not reachable with Tab: %s' % locator)

    page.route('**/api/v1/**', mock)
    try:
        for ok in (True, False):
            # Moving on before the result, or between the result and the end of the refresh.
            for early in (True, False):
                begin()
                if early:
                    tab_to(source)
                reply(ok)
                announced(ok)
                if not early:
                    tab_to(source)
                assert sync.is_disabled(), 'The refresh should still be running'
                refresh()
                settle()
                announced(ok)
                assert focused(source), (ok, early, page.evaluate('document.activeElement.outerHTML'))
                source.evaluate('''el => { window.presses = 0
                    document.addEventListener('click', e => { window.presses += el.contains(e.target) ? 1 : 100 }) }''')
                page.keyboard.press('Enter')
                assert page.evaluate('window.presses') == 1
                assert source.get_attribute('aria-expanded') == 'true'

            # Staying put: the pressed button is gone or was disabled, so lead to the result.
            begin()
            assert page.locator('.activity-panel [role=status]:empty').count() == 1, \
                'The live region must exist before its message'
            reply(ok)
            announced(ok)
            refresh()
            settle()
            assert focused(outcome), (ok, page.evaluate('document.activeElement.outerHTML'))
            page.keyboard.press('Tab')
            assert focused(page.get_by_role('button', name='Dismiss'))
            page.keyboard.press('Enter')
            outcome.wait_for(state='detached')

        # Another view of Activity still announces the result and keeps focus on its link.
        begin()
        view = page.locator('.activity-nav').get_by_role('link', name='Failed')
        view.focus()
        page.keyboard.press('Enter')
        page.locator('.activity-nav [aria-current=page]').get_by_text('Failed').wait_for()
        reply(True)
        announced(True)
        refresh()
        settle()
        assert focused(view), page.evaluate('document.activeElement.outerHTML')

        # Back moves neither focus nor the pointer, but it does leave the view.
        begin()
        page.evaluate("location.hash = '#/tools/activity/failed'")
        page.locator('.activity-nav [aria-current=page]').get_by_text('Failed').wait_for()
        reply(False)
        announced(False)
        refresh()
        settle()
        assert not focused(outcome)

        # An import can take minutes. It leads to its result only for someone who stayed.
        for stay in (True, False):
            state.update(failures=[], slow=False, ready=ready[:1])
            page.goto('about:blank')
            page.goto(BASE + '#/tools/activity')
            page.get_by_role('button', name='Import · Night Train').focus()
            page.keyboard.press('Enter')
            page.get_by_text('Importing…').wait_for()
            if not stay:
                tab_to(source)
            state.update(ready=[])
            replies.pop().fulfill(json=dict(message='Imported into your library.'))
            page.get_by_role('status').get_by_text('Imported Night Train.', exact=True).wait_for()
            settle()
            assert focused(outcome if stay else source), (stay, page.evaluate('document.activeElement.outerHTML'))

        # "Stop after this one" goes away with the last copy, so it leads to the result too.
        state.update(ready=ready)
        page.goto('about:blank')
        page.goto(BASE + '#/tools/activity')
        page.get_by_role('button', name='Import all 2').click()
        halt = page.get_by_role('button', name='Stop after this one')
        halt.focus()
        page.keyboard.press('Enter')
        state.update(ready=ready[1:])
        replies.pop().fulfill(json=dict(message='Imported into your library.'))
        page.get_by_role('status').get_by_text('Imported 1 of 2.', exact=True).wait_for()
        settle()
        assert focused(outcome) and not replies
        state.update(ready=[])

        # Typing elsewhere after a click is not interrupted. The filter needs a longer queue.
        state.update(moving=moving + [dict(moving[0], id='more' + str(n)) for n in range(4)])
        begin()
        field = page.get_by_label('Filter transfers')
        field.click()
        page.keyboard.type('sil')
        reply(True)
        announced(True)
        refresh()
        settle()
        page.keyboard.type('ver')
        assert field.input_value() == 'silver' and focused(field)

        state.update(moving=moving)

        # A different screen keeps its own focus, also when Activity is opened again.
        begin()
        link = page.locator('.desktop-sidebar').get_by_role('link', name='Calendar', exact=True)
        link.focus()
        page.keyboard.press('Enter')
        page.locator('.activity-panel').wait_for(state='detached')
        page.evaluate("location.hash = '#/tools/activity'")
        page.locator('.activity-panel').wait_for()
        reply(True)
        refresh()
        page.evaluate('() => new Promise(r => setTimeout(r, 300))')
        assert focused(link), page.evaluate('document.activeElement.outerHTML')
    finally:
        page.unroute('**/api/v1/**', mock)
