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
    good = 'Release blocked and removed from Basement. Now getting another one.'
    bad = 'Basement did not answer.'
    state = dict(failures=[failed], slow=False)
    replies, refreshes = [], []

    def answer(route, path):
        if path == 'queue':
            return route.fulfill(json=moving)
        rows = state['failures'] if 'status=failed' in route.request.url else []
        route.fulfill(json=dict(data=rows, meta=dict(lastPage=1, currentPage=1, total=len(rows))))

    def mock(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=True, media=['movies', 'tv']))
        if path == 'activity/counts':
            return route.fulfill(json=dict(
                active=2, importing=0, failed=len(state['failures']), failedRoutine=0, archived=0,
                stuckImporting=0, unmatchedPending=0, unreachable=[], stalled=0))
        if path.endswith('/replace'):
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
    source = page.locator('.activity-transfer').filter(has_text='Silver Coast').locator('summary')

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
                assert source.evaluate('el => el.parentElement.open')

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
        view = page.locator('.activity-switch').get_by_role('link', name='Importing')
        view.focus()
        page.keyboard.press('Enter')
        page.locator('.activity-switch [aria-current=page]').get_by_text('Importing').wait_for()
        reply(True)
        announced(True)
        refresh()
        settle()
        assert focused(view), page.evaluate('document.activeElement.outerHTML')

        # Back moves neither focus nor the pointer, but it does leave the view.
        begin()
        page.evaluate("location.hash = '#/tools/activity/importing'")
        page.locator('.activity-switch [aria-current=page]').get_by_text('Importing').wait_for()
        reply(False)
        announced(False)
        refresh()
        settle()
        assert not focused(outcome)

        # Typing elsewhere after a click is not interrupted.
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
