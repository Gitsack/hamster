"""TV details play the same episode, from the same second, as the dashboard."""
import os
import subprocess
import tempfile
from urllib.parse import parse_qs, urlsplit

from browser_helpers import check_width, wait_shown
from player_helpers import in_player, ranged

BASE = 'http://127.0.0.1:43337/'
SHOW = '00000000-0000-0000-0000-000000000501'
OTHER = '00000000-0000-0000-0000-000000000502'

def file_id(season, number):
    return f'00000000-0000-0000-0000-0000000{season}{number:04}'

def check_tv_resume(page):
    original = page.viewport_size
    with tempfile.TemporaryDirectory() as folder:
        target = os.path.join(folder, 'clip.webm')
        subprocess.run(['ffmpeg', '-loglevel', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=160x90:r=5',
            '-t', '60', '-g', '5', '-c:v', 'libvpx', '-deadline', 'realtime', '-cpu-used', '8', target],
            check=True, timeout=60)
        with open(target, 'rb') as file: clip = file.read()
    serve = ranged('video/webm', clip)
    me = page.evaluate("async () => (await fetch('/api/v1/me')).json()")
    state = {}

    def reset(resume=(), following=(), watched=(), missing=(), upcoming=False, user=None):
        """Regular episodes are 1x01, 1x02, 2x01 and 2x02. 2x02 airs in the future if upcoming."""
        def episode(season, number):
            ahead = upcoming and (season, number) == (2, 2)
            on_disk = not ahead and (season, number) not in missing
            return dict(id=f'e{season}-{number}', episodeNumber=number, title=f'Part {season}.{number}',
                hasFile=on_disk, episodeFileId=file_id(season, number) if on_disk else None,
                airDate='2999-01-01' if ahead else '2020-01-01')
        def entry(season, number, start=0, hidden=False):
            return dict(id=file_id(season, number), itemId=SHOW, kind='episode', section='tvshows',
                title=f'Part {season}.{number}', show='Harbor Lights', seasonNumber=season, episodeNumber=number,
                subtitle=f'Harbor Lights · S{season} E{number}', at='2026-01-02T20:00:00Z', start=start,
                transcode=False, duration=60, art=None, hidden=hidden)
        state.update(user=user or me,
            resume=[entry(*e) for e in resume], next=[entry(*e) for e in following],
            watched=[dict(id=f'e{s}-{n}', watchedAt='2026-01-01T00:00:00Z') for s, n in watched],
            show=dict(id=SHOW, title='Harbor Lights', episodeCount=5, downloadedEpisodeCount=4, seasons=[
                dict(seasonNumber=0, episodes=[episode(0, 1)]),
                dict(seasonNumber=1, episodes=[episode(1, 1), episode(1, 2)]),
                dict(seasonNumber=2, episodes=[episode(2, 1), episode(2, 2)])]))
        state['local'] = None

    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=False, media=['movies', 'tv']))
        if path == 'me':
            return route.fulfill(json=state['user'])
        if path == 'user/resume':
            return route.fulfill(status=204) if route.request.method == 'PUT' else route.fulfill(json=state['resume'])
        if path == 'user/next':
            show = parse_qs(url.query).get('show')
            # Like the server: the dashboard's list leaves out removed shows, details do not.
            return route.fulfill(json=[e for e in state['next'] if (e['itemId'] in show if show else not e['hidden'])])
        if path == 'user/watched/' + SHOW:
            return route.fulfill(json=state['watched'])
        if path == 'user/watched':
            return route.fulfill(json=dict(movies=[], shows=[]))
        if path == 'tvshows':
            return route.fulfill(json=[state['show']])
        if path == 'tvshows/' + SHOW:
            return route.fulfill(json=state['show'])
        if path.startswith(('tags', 'me/library')):
            return route.fulfill(json=[])
        if path.startswith('playback/episode/'):
            if path.endswith('/info'):
                return route.fulfill(json=dict(duration=60, container='video/webm', codecs=['vp8']))
            if path.endswith(('/subtitles', '/chapters')): return route.fulfill(json=[])
            if path.endswith('/next'): return route.fulfill(json=None)
            return serve(route)
        return route.fallback()

    visits = iter(range(1000))
    def visit(route):
        # A page saves its position again as it closes, so set this up in between.
        page.goto(BASE + 'favicon.svg')
        page.evaluate("""local => {
            localStorage.clear()
            if (!local) return
            const { user, ...mark } = local
            const now = Date.now()
            localStorage.setItem('hamster.playback.v1.' + user, JSON.stringify({
                updated: now, recent: [{ ...mark, transcode: false, updated: now }] }))
        }""", state['local'])
        page.goto(f'{BASE}?qa=tv-resume-{next(visits)}#/{route}')
    def details():
        visit('tvshows/' + SHOW)
        page.locator('.show-play button:enabled').wait_for()
    primary = page.locator('.show-play .primary')
    strip = page.locator('button.episode-upcoming')
    card = page.locator('.home-continue .resume-title')
    def plays(button, episode, start, title):
        """Press a button and compare what the player really loads."""
        button.click()
        player = page.get_by_label('Media player')
        player.get_by_text(title, exact=True).first.wait_for()
        in_player(page, f"m.src.endsWith('/{file_id(*episode)}') && m.currentTime > {start} && m.currentTime < {start + 8}")
        # One episode, as from the dashboard. The server says what follows.
        assert not player.get_by_label('Play queue').get_by_role('option').count()
        assert player.get_by_role('button', name='Report a problem').is_visible()
        player.get_by_role('button', name='Close player').click()
        player.wait_for(state='detached')
    def agree(episode, start, code, title):
        """The card, the main button and the line above the seasons all play the same."""
        visit('')
        wait_shown(card)
        assert f'{code} {title}' in card.get_attribute('aria-label'), card.get_attribute('aria-label')
        plays(card, episode, start, title)
        for button in (primary, strip):
            details()
            plays(button, episode, start, title)
        details()

    def local(user, episode, start):
        state['local'] = dict(user=user['id'], src='/api/v1/playback/episode/' + file_id(*episode), start=start)

    page.route('**/api/v1/**', mock)
    try:
        for size in (dict(width=390, height=844), dict(width=1280, height=844)):
            page.set_viewport_size(size)
            # The button on a phone leaves the time to its name and to the line above the seasons.
            time = lambda at: ' · ' + at if size['width'] > 600 else ''

            # Half an episode: it comes before the next one on both screens.
            reset(resume=[(1, 2, 20)], following=[(2, 1)], watched=[(1, 1)])
            agree((1, 2), 20, 'S01E02', 'Part 1.2')
            assert primary.inner_text() == 'Resume S01E02' + time('00:20'), primary.inner_text()
            assert primary.get_attribute('aria-label') == 'Resume S01E02 Part 1.2 at 00:20', primary.get_attribute('aria-label')
            assert strip.inner_text().split('\n') == ['Continue', 'S01E02 · Part 1.2', '1 min left'], strip.inner_text()
            check_width(page)
            assert primary.evaluate('b => b.scrollWidth <= b.clientWidth + 1')

            # A gap: 1x02 has no file, so 2x01 is next. 1x01 was never watched and stays a gap.
            reset(following=[(2, 1)], watched=[(1, 2)], missing=[(1, 2)])
            agree((2, 1), 0, 'S02E01', 'Part 2.1')
            assert primary.inner_text() == 'Play S02E01'
            assert strip.inner_text().split('\n') == ['Next up', 'S02E01 · Part 2.1']

            # Play all is in the menu and queues every file in order.
            page.get_by_role('button', name='More actions').click()
            assert page.locator('.item-tools:popover-open').bounding_box()['x'] >= 0
            page.locator('.item-tools').get_by_role('button', name='Play all Harbor Lights').click()
            player = page.get_by_label('Media player')
            in_player(page, f"m.src.endsWith('/{file_id(0, 1)}')")
            assert player.get_by_label('Play queue').locator('option').count() == 4
            player.get_by_role('button', name='Close player').click()

            # A position saved on this device a moment ago wins on both screens.
            reset(resume=[(1, 2, 20)])
            local(me, (1, 2), 40)
            visit('')
            wait_shown(card)
            assert card.get_attribute('aria-label').startswith('Resume Harbor Lights S01E02 Part 1.2 at 00:40')
            details()
            assert primary.inner_text() == 'Resume S01E02' + time('00:40'), primary.inner_text()

            # Removed from the dashboard: no card, but details still know the place.
            reset(following=[(2, 1, 0, True)], watched=[(1, 1), (1, 2)])
            details()
            assert primary.inner_text() == 'Play S02E01'
            visit('')
            page.get_by_label('Library overview').wait_for()
            page.wait_for_load_state('networkidle')
            assert not card.count()

            # New show: the first regular episode with a file, unless an air date is ahead.
            reset(missing=[(1, 1)])
            details()
            assert primary.inner_text() == 'Play S01E02'
            assert strip.inner_text().split('\n') == ['Start with', 'S01E02 · Part 1.2']
            plays(strip, (1, 2), 0, 'Part 1.2')
            reset(upcoming=True)
            details()
            assert primary.inner_text() == 'Play S01E01'
            assert 'S02E02' in strip.inner_text()
            # Nothing to play there yet, so it finds the episode in the list.
            strip.click()
            page.get_by_role('heading', name='1 match').wait_for()

            # Finished shows say so. There is no dashboard card to agree with.
            everything = [(1, 1), (1, 2), (2, 1), (2, 2)]
            done = page.locator('.episode-done')
            reset(watched=everything)
            details()
            assert primary.inner_text() == 'Replay S01E01'
            assert done.inner_text() == 'All episodes watched' and not strip.count()
            check_width(page)
            plays(primary, (1, 1), 0, 'Part 1.1')
            reset(watched=everything[:3], upcoming=True)
            details()
            assert done.inner_text() == 'All episodes on disk watched' and 'S02E02' in strip.inner_text()
            reset(watched=[(2, 2)])
            details()
            assert done.inner_text() == 'Nothing new after S02E02'
            assert primary.inner_text() == 'Play S01E01'

            # Another account on the same browser never sees the first one's place.
            reset(user=dict(me, id=OTHER, email='other@example.test'))
            local(me, (2, 1), 30)
            details()
            assert primary.inner_text() == 'Play S01E01', primary.inner_text()
    finally:
        page.unroute('**/api/v1/**', mock)
        page.set_viewport_size(original)
