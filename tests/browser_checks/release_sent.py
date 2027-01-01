from urllib.parse import parse_qs, urlsplit

from browser_helpers import check_width

BASE = 'http://127.0.0.1:43337/'
TITLE = 'Harbor.Lights.S01E02.1080p.WEB-NEW'
ITEM = 'tvshows/show/episodes/back'
REFUSED = 'Attic refused the release. Check the client before trying again.'
OTHER = 'Harbor.Lights.S01E02.1080p.WEB-OTHER'
# Three failures for each tab and size, and one more in the list for the outdated match.
EXPECTED_ERRORS = [(BASE + 'api/v1/' + ITEM + end, 502) for end in ('/search', '/download', '/search', '/download',
                                                                   '/search', '/download', '/download')] * 2


def check_release_sent(page):
    """Sending removes the pressed button, so the focus goes to the result, unless the person has
    moved on or closed the dialog. However often it is pressed, one release is sent. After a failure
    the focus goes to the error, and from there the keyboard leads to another try."""
    failed = dict(id='one', title='Old', status='failed', severity='error', errorMessage='Torrent failed', episodeId='back',
                  completedAt='2026-03-15T13:00:00Z', downloadClient='Attic',
                  media=dict(tvShowId='show', tvShowTitle='Harbor Lights', seasonNumber=1, episodeNumber=2, episodeTitle='Back'))
    release = dict(title=TITLE, token='pick', protocol='torrent', indexer='Pier', size=2**31, grabs=12, seeders=30, score=995,
                   accepted=True, rejections=[],
                   quality=dict(name='Web 1080p', resolution='1080p', codec='x264', hdr=None, audioCodec=None, languages=[]))
    # What Best match finds. A refused release can be out of the running the next time.
    other = dict(release, title=OTHER, token=None, score=700)
    first = dict(confirmToken='best', release=release, runnerUp=other, considered=3, eligible=3)
    second = dict(confirmToken='second', release=other, runnerUp=None, considered=2, eligible=1)
    match = dict(first)
    sent, held, looked = [], [], []

    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        body = route.request.post_data_json if route.request.method == 'POST' else None
        if path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['tv'])
        elif path == 'activity/counts':
            data = dict(active=0, importing=0, failed=1, failedRoutine=0, archived=0, stuckImporting=0, unmatchedPending=0,
                        unreachable=[], stalled=0)
        elif path == 'queue':
            data = []
        elif path == 'queue/history':
            found = [failed] if 'failed' in parse_qs(url.query).get('status', []) else []
            data = dict(data=found, meta=dict(lastPage=1, currentPage=1, total=len(found)))
        elif path == 'tvshows/show':
            data = dict(id='show', title='Harbor Lights', seasons=[dict(seasonNumber=1, episodes=[
                dict(id='back', episodeNumber=2, title='Back', requested=True, hasFile=False, downloading=False)])])
        elif path == ITEM + '/search' and 'confirmToken' not in body:
            looked.append(path)
            data = dict(match, found=True, client=dict(name='Attic'), profile='HD', sources=1, reasons=[], skippedIndexers=[],
                        episodeId='back')
        elif path == ITEM + '/releases':
            looked.append(path)
            data = dict(sources=1, skippedIndexers=[], hasFile=False, results=[release],
                        clients=[dict(id='attic', name='Attic', protocol='torrent')])
        elif path in (ITEM + '/search', ITEM + '/download'):
            # Answered by the test, so that something can happen while it is sending.
            sent.append((path, body))
            held.append(route)
            return None
        else:
            return route.fallback()
        route.fulfill(json=data)

    page.route('**/api/v1/**', mock)
    dialog = page.locator('dialog.release-dialog')
    opener = page.get_by_role('button', name='Choose a release · Harbor Lights · S01E02 · Back', exact=True)
    close = dialog.get_by_role('button', name='Close releases')
    sending = dialog.get_by_role('button', name='Sending…', exact=True)
    at = lambda place: place.evaluate('e => e === document.activeElement')

    def tab_to(place):
        for _ in range(25):
            page.keyboard.press('Tab')
            if at(place):
                return
        raise AssertionError(page.evaluate('document.activeElement.outerHTML'))

    def answer(refused=False):
        # The reply is in and the screen has settled.
        with page.expect_response(lambda r: r.url.endswith(sent[-1][0])):
            held.pop().fulfill(**(dict(status=502, json=dict(error=REFUSED)) if refused else dict(json=dict(success=True))))
        page.wait_for_timeout(150)

    def best():
        button = dialog.get_by_role('button', name='Confirm download', exact=True)
        button.wait_for()
        return button, dialog.get_by_role('status').filter(has_text='Added to queue.'), (ITEM + '/search', dict(confirmToken='best'))

    def listed():
        dialog.get_by_role('button', name='All releases', exact=True).click()
        dialog.get_by_role('button', name='Download ' + TITLE).click()
        button = dialog.get_by_role('button', name='Add to queue', exact=True)
        button.wait_for()
        return button, dialog.get_by_role('status').filter(has_text='Queued'), (
            ITEM + '/download', dict(token='pick', downloadClientId='attic', overrideProfile=False))

    for width, height, theme in ((320, 640, 'dark'), (1280, 844, 'light')):
        page.set_viewport_size(dict(width=width, height=height))
        page.emulate_media(color_scheme=theme)
        page.goto(BASE + f'?qa=release-sent-{width}#/tools/activity/failed')
        page.get_by_role('button', name='Details for Harbor Lights · S01E02 · Back', exact=True).click()
        for tab in (best, listed):
            def start():
                sent.clear()
                opener.focus()
                page.keyboard.press('Enter')
                button, result, call = tab()
                tab_to(button)
                page.keyboard.press('Enter')
                page.keyboard.press('Enter')
                sending.wait_for()
                assert sent == [call], sent
                return result

            # Waiting for the answer: the result takes over, on screen, and Tab goes on from there.
            result = start()
            answer()
            assert at(result), page.evaluate('document.activeElement.outerHTML')
            box = result.bounding_box()
            assert box['y'] >= 0 and box['y'] + box['height'] <= height and box['x'] + box['width'] <= width, box
            check_width(page)
            page.keyboard.press('Enter')
            page.keyboard.press('Shift+Tab')
            assert page.evaluate("!!document.activeElement.closest('dialog.release-dialog')") and not at(result)
            page.keyboard.press('Escape')
            dialog.wait_for(state='detached')
            assert at(opener) and len(sent) == 1, sent

            # Escape from the result itself.
            result = start()
            answer()
            assert at(result)
            page.keyboard.press('Escape')
            dialog.wait_for(state='detached')
            assert at(opener) and len(sent) == 1, sent

            # Moved on while it was sending.
            result = start()
            tab_to(close)
            answer()
            result.wait_for()
            assert at(close) and len(sent) == 1, sent
            page.keyboard.press('Enter')
            dialog.wait_for(state='detached')
            assert at(opener)

            # Closed while it was sending. The late answer changes nothing.
            start()
            page.keyboard.press('Escape')
            dialog.wait_for(state='detached')
            assert at(opener)
            answer()
            assert at(opener) and len(sent) == 1, sent

            # Two presses in the same moment, before the button can be disabled.
            page.keyboard.press('Enter')
            sent.clear()
            tab()[0].evaluate('e => { e.click(); e.click() }')
            sending.wait_for()
            page.wait_for_timeout(100)
            assert len(sent) == 1, sent
            answer()
            page.keyboard.press('Escape')
            dialog.wait_for(state='detached')

            # Refused: the error takes over, on screen. The alert speaks once, the focused group is only named.
            start()
            answer(refused=True)
            group = dialog.get_by_role('group', name='Error', exact=True)
            assert at(group), page.evaluate('document.activeElement.outerHTML')
            alert = dialog.get_by_role('alert')
            assert alert.count() == 1 and alert.inner_text().startswith(REFUSED)
            assert dialog.get_by_text(REFUSED).count() == 1 and not group.get_attribute('aria-describedby')
            box = group.bounding_box()
            assert box['y'] >= 0 and box['y'] + box['height'] <= height and box['x'] + box['width'] <= width, box
            check_width(page)
            page.keyboard.press('Enter')
            assert len(sent) == 1, sent
            # The next stop looks again, which sends nothing by itself.
            again = group.get_by_role('button', name='Check again' if tab is best else 'Try again', exact=True)
            page.keyboard.press('Tab')
            assert at(again)
            looked.clear()
            page.keyboard.press('Enter')
            page.keyboard.press('Enter')
            group.wait_for(state='detached')
            if tab is best:
                button = dialog.get_by_role('button', name='Confirm download', exact=True)
                button.wait_for()
                assert at(dialog.get_by_role('button', name='Check again', exact=True))
                page.wait_for_timeout(100)
                assert looked and set(looked) == {ITEM + '/search'}, looked
            else:
                # Back at the same release, where it can be chosen again.
                row = dialog.get_by_role('button', name='Download ' + TITLE)
                page.wait_for_function("name => document.activeElement.getAttribute('aria-label') === name", arg='Download ' + TITLE)
                assert at(row) and looked == [ITEM + '/releases'], looked
                page.keyboard.press('Enter')
                button = dialog.get_by_role('button', name='Add to queue', exact=True)
                button.wait_for()
            assert len(sent) == 1, sent
            tab_to(button)
            page.keyboard.press('Enter')
            page.keyboard.press('Enter')
            sending.wait_for()
            assert len(sent) == 2, sent
            answer()
            result = dialog.get_by_role('status').filter(has_text='Added to queue.' if tab is best else 'Queued')
            assert at(result) and not dialog.get_by_role('alert').count()
            page.keyboard.press('Escape')
            dialog.wait_for(state='detached')
            assert at(opener) and len(sent) == 2, sent

            # Refused after moving on, and after closing.
            start()
            tab_to(close)
            answer(refused=True)
            dialog.get_by_role('alert').wait_for()
            assert at(close)
            page.keyboard.press('Enter')
            dialog.wait_for(state='detached')
            start()
            page.keyboard.press('Escape')
            dialog.wait_for(state='detached')
            answer(refused=True)
            assert at(opener) and not dialog.count() and len(sent) == 1, sent

        # Best match was answered before the list failed. Going back looks again for the same episode and
        # says nothing about the old release any more. Only confirming the new one sends it.
        sent.clear()
        page.keyboard.press('Enter')
        dialog.get_by_text('Scores 295 points more than the next best of 3').wait_for()
        tab_to(listed()[0])
        page.keyboard.press('Enter')
        sending.wait_for()
        answer(refused=True)
        looked.clear()
        match.update(second)
        back = dialog.get_by_role('button', name='Best match', exact=True)
        back.focus()
        page.keyboard.press('Enter')
        confirm = dialog.get_by_role('button', name='Confirm download', exact=True)
        dialog.locator('.best-proposal > strong').get_by_text(OTHER, exact=True).wait_for()
        dialog.get_by_text('The only one of 2 releases that qualifies').wait_for()
        shown = dialog.locator('.best-match').inner_text()
        assert TITLE not in shown and '295 points' not in shown and REFUSED not in shown, shown
        assert dialog.get_by_label('Episode', exact=True).input_value() == 'back' and at(back)
        page.wait_for_timeout(150)
        assert set(looked) == {ITEM + '/search'} and [path for path, _ in sent] == [ITEM + '/download'], (looked, sent)
        tab_to(confirm)
        page.keyboard.press('Enter')
        page.keyboard.press('Enter')
        sending.wait_for()
        assert sent[1:] == [(ITEM + '/search', dict(confirmToken='second'))], sent
        answer()
        assert at(dialog.get_by_role('status').filter(has_text='Added to queue.'))
        match.update(first)
        page.keyboard.press('Escape')
        dialog.wait_for(state='detached')
    page.emulate_media(color_scheme=None)
