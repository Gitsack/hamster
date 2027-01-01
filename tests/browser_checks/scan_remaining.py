import time

NEXT_STEP = ('http://127.0.0.1:43337/api/v1/imports/candidates?rootId=00000000-0000-0000-0000-0000000000f1&kind=movie'
             '&after=Shelf%2003%2FInvented%200199.mkv')
EXPECTED_ERRORS = [(NEXT_STEP, 503)] + [(NEXT_STEP, 409)] * 12

def check_scan_remaining(page):
    """Scan remaining: progress, Stop, Resume, errors, no progress, leaving, and a complete list."""
    from urllib.parse import parse_qs, urlsplit

    roots = [dict(id='00000000-0000-0000-0000-0000000000f%d' % i, name=name, media='movies')
             for i, name in ((1, 'Long shelf'), (2, 'Other shelf'))]
    names = [f'Shelf {i // 50:02}/Invented {i:04}.mkv' for i in range(1050)]
    asked, held, posts, open_steps = [], [], [], [0]
    mode = dict(hold=None, fail=None, still=None, away=None, lost=None, skip=None)

    def answer(route, params):
        after = params.get('after')
        start = names.index(after) + 1 if after else 0
        part = names[start:start + 100]
        # The first file of each step repeats the last one of the step before.
        files = names[max(0, start - 1):start + 100]
        last = after if mode['still'] == len(asked) else part[-1]
        open_steps[0] -= 1
        try:
            route.fulfill(json=dict(
                files=[dict(path=p, matches=[dict(id='m', label='Invented · 2001')] if p == names[0] else []) for p in files],
                registered=2, skipped=int(mode['skip'] == len(asked)) * 7,
                unreadable=['Shelf 02/Locked %d' % i for i in range(5)] if mode['skip'] == len(asked) else [], tooDeep=False, targetsLimited=False, truncated=True,
                next=last if start + 100 < len(names) else None))
        except Exception:
            pass  # The page gave up on this step.

    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        params = {key: value[0] for key, value in parse_qs(url.query).items()}
        if route.request.method != 'GET':
            posts.append(path)
        if path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['movies', 'tv', 'music', 'books'])
        elif path == 'imports/roots':
            data = roots
        elif path.endswith('/scan-status'):
            data = dict(status='idle', isScanning=False)
        elif path == 'files/browse-completed':
            data = dict(entries=[], importing=[], truncated=False, skipped=0)
        elif path == 'files/cleanup-completed':
            data = dict(items=[])
        elif path == 'imports/candidates':
            asked.append(params.get('after'))
            open_steps[0] += 1
            assert open_steps[0] == 1, 'One step at a time'
            if mode['fail'] == len(asked):
                open_steps[0] -= 1
                return route.abort()
            if mode['away'] == len(asked):
                open_steps[0] -= 1
                return route.fulfill(status=503, json=dict(error='“Shelf 04” could not be read. Reconnect the storage.'))
            if mode['lost'] and len(asked) in mode['lost']:
                open_steps[0] -= 1
                return route.fulfill(status=409, json=dict(error=(
                    'The scan stopped at “%s”, which can no longer be found. The rest of the folder was not checked. '
                    'Check the folder and its storage. If the entry is back, resume the scan. '
                    'Otherwise scan again from the start.') % asked[-1]))
            if mode['hold'] == len(asked):
                return held.append((route, params))
            return answer(route, params)
        elif path == 'imports/preview':
            data = dict(token='t', title='Invented · 2001', bytes=1024, destination='/media/shelf/' + names[0])
        elif path == 'imports/confirm':
            data = dict(fileId='f')
        else:
            return route.fallback()
        route.fulfill(json=data)

    def fits():
        assert page.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1'), page.viewport_size
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), page.viewport_size

    def wait_held():
        for _ in range(200):
            if held:
                return
            page.wait_for_timeout(20)
        raise AssertionError('No step was held')

    def quiet(count):
        page.wait_for_timeout(300)
        assert len(asked) == count, asked

    def button(name):
        return page.get_by_role('button', name=name, exact=True)

    def start(tag, hold=None, fail=None, still=None, away=None, lost=None, skip=None):
        for item in (asked, held, posts):
            item.clear()
        open_steps[0] = 0
        mode.update(hold=hold, fail=fail, still=still, away=away, lost=lost, skip=skip)
        page.goto('http://127.0.0.1:43337/?qa=remaining-' + tag + '#/tools/imports/library')
        page.get_by_label('Registered folder').select_option(roots[0]['id'])
        button('Scan folder').click()
        button('Scan remaining').click()

    rows = page.locator('.import-row')
    status = page.locator('.import-more [role=status]')
    page.route('**/api/v1/**', mock)
    for width, scheme in ((1280, 'light'), (390, 'dark'), (320, 'light')):
        page.set_viewport_size(dict(width=width, height=844))
        page.emulate_media(color_scheme=scheme)

        # Stop finishes the running step, keeps its files and asks for nothing more.
        start(f'stop-{width}', hold=4, fail=7)
        wait_held()
        status.get_by_text('Scanning the rest of this folder').wait_for()
        page.get_by_text('306 files checked in 3 steps, up to').wait_for()
        assert rows.count() == 100
        # Stop is in view at the top of a long page, above the phone tabs.
        page.evaluate('scrollTo(0, 0)')
        box = button('Stop').bounding_box()
        assert box['y'] + box['height'] <= 844 - (57 if width < 640 else 0), box
        assert not page.locator('.import-file > fieldset').is_disabled()
        fits()
        button('Stop').click()
        assert page.get_by_role('button', name='Stop').is_disabled()
        answer(*held.pop())
        status.get_by_text('Scan paused.').wait_for()
        page.get_by_text('408 files checked in 4 steps, up to').wait_for()
        quiet(4)

        # An error keeps the files. Resume asks for the same step again.
        button('Resume scan').click()
        page.locator('.import-more [role=alert]').get_by_text('Hamster could not be reached.').wait_for()
        quiet(7)
        page.get_by_text('612 files checked in 6 steps, up to').wait_for()
        fits()
        button('Resume scan').click()
        status.get_by_text('End of folder.').wait_for()
        ends = [names[i] for i in range(99, 1000, 100)]
        assert asked == [None, *ends[:6], *ends[5:]], asked
        assert not posts, posts

        # Every file once, although the steps overlap, with one page in the document.
        page.evaluate('scrollTo(0, document.body.scrollHeight)')
        shown = []
        for number in range(1, 12):
            page.get_by_text(f'Page {number} of 11', exact=True).wait_for()
            assert rows.count() <= 100
            shown += page.locator('.import-row code').all_inner_texts()
            if number < 11:
                button('Next').click()
        assert shown == names
        page.get_by_label('Filter scan results').fill('invented 1049')
        page.wait_for_function('document.querySelectorAll(".import-row").length === 1')
        assert page.locator('.import-row code').inner_text() == names[-1]
        fits()

    # Slow storage: Stop does not wait for a step that hangs. Resume asks for it again.
    start('slow', hold=3)
    wait_held()
    clicked = time.monotonic()
    button('Stop').click()
    status.get_by_text('Scan paused.').wait_for()
    assert time.monotonic() - clicked < 3
    page.get_by_text('204 files checked in 2 steps, up to').wait_for()
    answer(*held.pop())
    quiet(3)
    button('Resume scan').click()
    status.get_by_text('End of folder.').wait_for()
    assert asked[2] == asked[3] and len(asked) == 12, asked
    assert page.locator('.import-summary strong').first.inner_text() == '1050'

    # The same when the very first automatic step hangs.
    start('first', hold=2)
    wait_held()
    button('Stop').click()
    status.get_by_text('Scan paused.').wait_for()
    answer(*held.pop())
    quiet(2)
    button('Resume scan').wait_for()

    # Storage that goes away pauses the scan with its reason. Resume finds every file once.
    start('away', away=3)
    page.locator('.import-more [role=alert]').get_by_text('“Shelf 04” could not be read.').wait_for()
    status.get_by_text('Scan incomplete.').wait_for()
    assert not page.get_by_text('End of folder').count()
    quiet(3)
    button('Resume scan').click()
    status.get_by_text('End of folder.').wait_for()
    assert page.locator('.import-summary strong').first.inner_text() == '1050'

    # A position that is gone leaves the scan incomplete, however often it is resumed. It goes
    # on when the entry is back, and a new scan from the start works without it.
    for width, scheme in ((1280, 'light'), (390, 'dark'), (320, 'light')):
        page.set_viewport_size(dict(width=width, height=844))
        page.emulate_media(color_scheme=scheme)
        for again in (False, True):
            start(f'lost-{width}-{again}', lost=(3, 4))
            for count, name in ((3, 'Resume scan'), (4, 'Scan again from the start' if again else 'Resume scan')):
                status.get_by_text('Scan incomplete. Files may be missing from this list.').wait_for()
                page.locator('.import-more [role=alert]').get_by_text(names[199]).wait_for()
                assert not page.get_by_text('End of folder').count()
                quiet(count)
                assert page.locator('.import-summary strong').first.inner_text() == '200'
                fits()
                button(name).click()
            if again:
                page.get_by_text('102 files checked in 1 step, up to').wait_for()
                assert asked[4:] == [None], asked
                assert not button('Scan again from the start').count()
                button('Scan remaining').click()
            status.get_by_text('End of folder. Scan again').wait_for()
            assert page.locator('.import-summary strong').first.inner_text() == '1050'

    # Unreadable entries are named, and the end does not pass for a complete scan.
    start('skipped', skip=2)
    status.get_by_text('End of folder, but not everything could be read.').wait_for()
    page.get_by_text('7 entries could not be read. Files may be missing here.').wait_for()
    assert page.locator('.import-skipped li').count() == 6
    fits()

    # A step that returns the same position ends the run.
    start('still', still=3)
    page.get_by_text('The scan did not get any further.').wait_for()
    quiet(3)

    # Another folder drops the running step and its answer.
    start('folder', hold=3)
    wait_held()
    page.get_by_label('Registered folder').select_option(roots[1]['id'])
    answer(*held.pop())
    quiet(3)
    assert not rows.count() and not status.count()

    # Leaving the tab ends the scan. Coming back offers to resume it.
    start('leave', hold=3)
    wait_held()
    page.get_by_role('link', name='Download folder', exact=True).click()
    answer(*held.pop())
    quiet(3)
    page.get_by_role('link', name='Library folders', exact=True).click()
    page.get_by_text('204 files checked in 2 steps, up to').wait_for()
    mode['hold'] = 5
    button('Resume scan').click()
    wait_held()
    page.evaluate("location.hash = '#/movies'")
    page.locator('.movie').first.wait_for()
    answer(*held.pop())
    quiet(5)

    # Reviewing a match ends the scan too. Only the confirmed file is linked.
    start('review', hold=3)
    wait_held()
    rows.first.get_by_role('button', name='Review').click()
    button('Confirm link').wait_for()
    answer(*held.pop())
    quiet(3)
    assert posts == ['imports/preview'], posts
    assert button('Resume scan').is_disabled()
    button('Confirm link').click()
    page.get_by_text('Linked Invented · 2001.').wait_for()
    button('Resume scan').click()
    status.get_by_text('End of folder.').wait_for()
    assert page.locator('.import-summary strong').first.inner_text() == '1049'
    assert posts == ['imports/preview', 'imports/confirm'], posts
    page.unroute('**/api/v1/**')
