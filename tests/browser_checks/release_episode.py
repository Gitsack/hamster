from urllib.parse import parse_qs, urlsplit

from browser_helpers import check_width

BASE = 'http://127.0.0.1:43337/'


def check_release_episode(page):
    """Choosing a release for a failed episode opens at that episode, not at the first missing one.
    Releases with several episodes are marked and can still be sent on purpose."""
    episodes = [dict(id=i, episodeNumber=n, title=t, requested=True, hasFile=False, downloading=False)
                for n, (i, t) in enumerate((('arrival', 'Arrival'), ('return', 'Return'), ('farewell', 'Farewell')), 1)]
    failed = dict(id='failed', title='Harbor.Lights.S01E02.1080p.WEB-OLD', status='failed', severity='error',
                  errorMessage='Torrent failed', completedAt='2026-03-15T13:00:00Z', downloadClient='Attic', episodeId='return',
                  media=dict(tvShowId='show', tvShowTitle='Harbor Lights', seasonNumber=1, episodeNumber=2,
                             episodeTitle='Return'))
    # A routine failure offers the other button for the same dialog.
    whole = dict(failed, id='whole', title='Silver.Coast.S01.1080p.WEB-OLD', severity='info', episodeId=None,
                 media=dict(tvShowId='coast', tvShowTitle='Silver Coast'))
    several = 'Contains several episodes'
    calls = []

    def release(code, reason=None):
        return dict(title='Harbor.Lights.' + code + '.1080p.WEB-NEW', token=code, protocol='torrent', indexer='Pier', size=2**31,
                    grabs=12, seeders=None, score=995,
                    quality=dict(name='Web 1080p', resolution='1080p', codec='x264', hdr=None, audioCodec=None, languages=[]),
                    accepted=not reason, rejections=[reason] if reason else [])

    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        if path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['tv'])
        elif path == 'activity/counts':
            data = dict(active=0, importing=0, failed=2, failedRoutine=0, archived=0, stuckImporting=0, unmatchedPending=0,
                        unreachable=[], stalled=0)
        elif path == 'queue':
            data = []
        elif path == 'queue/history':
            rows = [failed, whole] if 'failed' in parse_qs(url.query).get('status', []) else []
            data = dict(data=rows, meta=dict(lastPage=1, currentPage=1, total=len(rows)))
        elif path == 'tvshows/show':
            data = dict(id='show', title='Harbor Lights', seasons=[dict(seasonNumber=1, episodes=episodes)])
        elif path.startswith('tvshows/show/') and path.endswith('/search'):
            calls.append((path, route.request.post_data_json))
            # Without an episode the server proposes the first missing one.
            code = 'S01E02' if '/episodes/return/' in path else 'S01E01'
            data = dict(found=True, confirmToken='best', client=dict(name='Attic'), profile='HD', release=release(code), sources=1,
                        considered=1, eligible=1, reasons=[], skippedIndexers=[], episodeId='return' if code == 'S01E02' else 'arrival')
        elif path.startswith('tvshows/show/') and path.endswith('/releases'):
            calls.append((path, parse_qs(url.query).get('q')))
            data = dict(sources=1, skippedIndexers=[], hasFile=False,
                        results=[release('S01E02'), release('S01E01-E03', several), release('S01E02E03', several)],
                        clients=[dict(id='attic', name='Attic', protocol='torrent')])
        elif path.startswith('tvshows/show/') and path.endswith('/download'):
            calls.append((path, route.request.post_data_json))
            data = dict(success=True)
        else:
            return route.fallback()
        route.fulfill(json=data)

    page.route('**/api/v1/**', mock)
    dialog = page.locator('dialog.release-dialog')
    for width in (1280, 390):
        calls.clear()
        page.set_viewport_size(dict(width=width, height=844))
        page.goto(BASE + f'?qa=release-episode-{width}#/tools/activity/failed')
        choose = page.get_by_role('button', name='Choose a release · Harbor Lights · S01E02 · Return', exact=True)
        for title in ('Harbor Lights · S01E02 · Return', 'Silver Coast'):
            page.get_by_role('button', name='Details for ' + title, exact=True).click()
        choose.wait_for()
        # Voice control matches what is shown, so every name starts with it.
        for button in (choose, page.get_by_role('button', name='Choose a release · Silver Coast', exact=True)):
            shown = button.inner_text().strip()
            assert shown, width
            assert button.get_attribute('aria-label').startswith(shown), shown
        assert choose.inner_text() == 'Choose a release'
        page.get_by_role('button', name='Details for Harbor Lights · S01E02 · Return', exact=True).focus()
        page.keyboard.press('Tab')
        assert choose.evaluate('e => e === document.activeElement && e.matches(":focus-visible")')
        page.keyboard.press('Enter')
        dialog.get_by_role('button', name='Confirm download').wait_for()
        assert dialog.get_by_label('Episode', exact=True).input_value() == 'return', calls
        dialog.locator('.best-proposal > strong').filter(has_text='S01E02').wait_for()
        dialog.get_by_role('button', name='All releases', exact=True).click()
        dialog.get_by_role('button', name='Download ' + release('S01E02')['title']).wait_for()
        # Neither tab sends a text, so the server searches for the same stored one.
        assert calls == [('tvshows/show/episodes/return/search', {}),
                         ('tvshows/show/episodes/return/releases', None)], calls
        calls.clear()
        assert dialog.get_by_text('Review · 995 pts').count() == 2
        for code in ('S01E01-E03', 'S01E02E03'):
            row = dialog.locator('.release-item').filter(has_text=code + '.')
            row.locator('.release-reason').get_by_text(several, exact=True).wait_for()
            row.get_by_role('button', name='Download ' + release(code)['title']).click()
            row.locator('.release-confirm').get_by_text(several + '. Sends to Attic').wait_for()
        check_width(page)
        assert not calls, calls
        dialog.get_by_role('button', name='Queue anyway').click()
        dialog.get_by_text('Queued', exact=True).wait_for()
        assert calls == [('tvshows/show/episodes/return/download',
                          dict(token='S01E02E03', downloadClientId='attic', overrideProfile=True))], calls
        page.keyboard.press('Escape')
        dialog.wait_for(state='detached')
        assert choose.evaluate('e => e === document.activeElement'), 'Focus returns to the button'
