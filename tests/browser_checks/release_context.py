from urllib.parse import parse_qs, urlsplit

from browser_helpers import check_width

BASE = 'http://127.0.0.1:43337/'
LONG = 'The Extraordinary Chronicles of the Lighthouse Keepers of Amber Coast'
PART = 'In Which the Harbourmaster Finally Explains the Night Ferry, Part '
WARNING = 'SlowDock did not answer, so a better release may exist'


def check_release_context(page):
    """With focus on Confirm download a small screen still tells what is sent: title, episode and release."""
    episodes = [dict(id=f'e{n}', episodeNumber=n, title=PART + str(n), requested=True, hasFile=False, downloading=False)
                for n in (1, 2, 3)]
    failure = dict(status='failed', severity='error', errorMessage='Torrent failed', completedAt='2026-03-15T13:00:00Z',
                   downloadClient='Attic')
    rows = [dict(failure, id='one', title='Old', episodeId='e2',
                 media=dict(tvShowId='show', tvShowTitle=LONG, seasonNumber=1, episodeNumber=2, episodeTitle=PART + '2')),
            dict(failure, id='two', title='Old', media=dict(movieId='river', movieTitle='River'))]
    name = lambda code, group: LONG.replace(' ', '.') + f'.{code}.1080p.WEB-DL.H264-{group}'
    sent = []

    def release(title):
        return dict(title=title, token=title, protocol='torrent', indexer='Pier', size=2**31, grabs=12, seeders=3, score=995,
                    accepted=True, rejections=[],
                    quality=dict(name='Web 1080p', resolution='1080p', codec='x264', hdr=None, audioCodec=None, languages=[]))

    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        item = path.split('/episodes/')[1].split('/')[0] if '/episodes/' in path else 'e1'
        film = path.startswith('movies/')
        code = 'S01E0' + item[1]
        if path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['tv', 'movies'])
        elif path == 'activity/counts':
            data = dict(active=0, importing=0, failed=2, failedRoutine=0, archived=0, stuckImporting=0, unmatchedPending=0,
                        unreachable=[], stalled=0)
        elif path == 'queue':
            data = []
        elif path == 'queue/history':
            found = rows if 'failed' in parse_qs(url.query).get('status', []) else []
            data = dict(data=found, meta=dict(lastPage=1, currentPage=1, total=len(found)))
        elif path == 'tvshows/show':
            data = dict(id='show', title=LONG, seasons=[dict(seasonNumber=1, episodes=episodes)])
        elif path.endswith('/search'):
            body = route.request.post_data_json
            if 'confirmToken' in body:
                sent.append((path, body))
                return route.fulfill(json=dict(grabbed=True))
            # Another client stands for another choice in Profile & client.
            other = body.get('downloadClientId') == 'cellar'
            best = 'River.2024.1080p.WEB-DL.H264-FILM' if film else name(code, 'OTHER' if other else 'SINGLE')
            data = dict(found=True, confirmToken='token-' + item, client=dict(name='Cellar' if other else 'Attic'), profile='HD',
                        release=release(best), runnerUp=release('River.2024.1080p.WEB-NEXT' if film else name(code, 'NEXT')), sources=2,
                        considered=7, eligible=2, reasons=[], skippedIndexers=['SlowDock'], episodeId=None if film else item)
        elif path == 'qualityprofiles':
            data = []
        elif path == 'downloadclients':
            data = [dict(id='cellar', name='Cellar', enabled=True, type='qbittorrent')]
        else:
            return route.fallback()
        route.fulfill(json=data)

    page.route('**/api/v1/**', mock)
    dialog = page.locator('dialog.release-dialog')
    confirm = dialog.get_by_role('button', name='Confirm download', exact=True)
    sends = dialog.locator('.best-actions > span')
    # Really on screen, not only in the page: nothing scrolled it away and nothing covers it.
    seen = """(e, all) => { const r = e.getBoundingClientRect(), box = e.closest('dialog').getBoundingClientRect()
      const at = (x, y) => { const hit = document.elementFromPoint(x, y); return !!hit && (e === hit || e.contains(hit)) }
      const ends = [...e.getClientRects()].map(l => at(l.x + 2, l.y + l.height / 2))
      return r.top >= box.top && r.bottom <= innerHeight && (all ? ends.every(Boolean) : ends.some(Boolean)) }"""

    def expect(text, full):
        """Read once by eye and once by ear, each time with the current choice."""
        dialog.locator('.best-proposal > strong').get_by_text(full, exact=True).wait_for()
        assert sends.inner_text() == text, sends.inner_text()
        said = confirm.evaluate('''e => e.getAttribute('aria-describedby').split(' ').map(id => {
          const copy = document.getElementById(id).cloneNode(true)
          copy.querySelectorAll('[aria-hidden]').forEach(x => x.remove()); return copy.textContent }).join(' ')''')
        assert said.startswith(full + ' Sends ') and said.count(full) == 1, said
        assert dialog.get_by_text(full, exact=True).count() == 1, 'The long name is there once'
        dialog.get_by_text(WARNING, exact=True).wait_for()
        check_width(page)

    def tab_to_confirm(back=False):
        for _ in range(20):
            page.keyboard.press('Shift+Tab' if back else 'Tab')
            if confirm.evaluate('e => e === document.activeElement'):
                break
        assert confirm.evaluate('e => e === document.activeElement && e.matches(":focus-visible")')
        page.wait_for_timeout(100)
        for part in (confirm, sends):
            assert part.evaluate(seen, True), (page.viewport_size, back, part.evaluate('e => e.outerHTML'))

    choose = lambda value: dialog.get_by_label('Episode', exact=True).select_option(value)
    text = lambda code, group='SINGLE', client='Attic': f'Sends {code} · Web 1080p · …H264-{group} to {client}'
    for width, height, theme in ((320, 640, 'dark'), (320, 420, 'light'), (1280, 844, 'light')):
        sent.clear()
        page.set_viewport_size(dict(width=width, height=height))
        page.emulate_media(color_scheme=theme)
        page.goto(BASE + f'?qa=release-context-{width}-{height}#/tools/activity/failed')
        page.get_by_role('button', name='Details for ' + LONG).click()
        page.get_by_role('button', name='Choose a release · ' + LONG).click()
        expect(text('S01E02'), name('S01E02', 'SINGLE'))
        tab_to_confirm()
        # The header keeps the end of a long title, where shows of one series differ.
        head = dialog.locator('.ws-head p')
        assert head.inner_text() == LONG and head.evaluate(seen, True)
        assert head.evaluate('e => e.scrollHeight <= e.clientHeight + 1 && e.scrollWidth <= e.clientWidth')
        if width == 320:
            assert not dialog.locator('.best-proposal > strong').evaluate(seen, True), 'The full name has scrolled away'
            assert not dialog.get_by_label('Episode', exact=True).evaluate(seen, True)
        # Coming back from below.
        page.keyboard.press('Tab')
        dialog.locator('.ws-body').evaluate('e => e.scrollTo(0, e.scrollHeight)')
        tab_to_confirm(back=True)

        choose('e3')
        expect(text('S01E03'), name('S01E03', 'SINGLE'))
        # For the entire show the server picks an episode, which only the answer knows.
        choose('')
        expect(text('S01E01'), name('S01E01', 'SINGLE'))
        choose('e2')
        expect(text('S01E02'), name('S01E02', 'SINGLE'))
        dialog.get_by_role('button', name='Profile & client').click()
        dialog.get_by_label('Download client').select_option('cellar')
        dialog.get_by_role('button', name='Preview best match').click()
        expect(text('S01E02', 'OTHER', 'Cellar'), name('S01E02', 'OTHER'))
        assert not sent, sent
        confirm.focus()
        page.keyboard.press('Enter')
        dialog.get_by_text('Added to queue.').wait_for()
        assert sent == [('tvshows/show/episodes/e2/search', dict(confirmToken='token-e2'))], sent
        assert not sends.count()
        page.keyboard.press('Escape')

        page.get_by_role('button', name='Details for River', exact=True).click()
        page.get_by_role('button', name='Choose a release · River', exact=True).click()
        expect('Sends Web 1080p · …H264-FILM to Attic', 'River.2024.1080p.WEB-DL.H264-FILM')
        page.keyboard.press('Escape')
    page.emulate_media(color_scheme=None)
