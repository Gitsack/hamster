import os
import re
import subprocess
import tempfile
import time

from player_helpers import in_player, ranged

SHOW = '00000000-0000-0000-0000-0000000004'

def episode(show, name, number, title, at, **extra):
    return dict(id=f'file-{show}-{number}', itemId=SHOW + show, kind='episode', section='tvshows',
                title=title, show=name, seasonNumber=2, episodeNumber=number,
                subtitle=f'{name} · S2 E{number}', at=at, start=0, transcode=False,
                duration=2700, art=None, **extra)

def check_next_episode(page):
    from urllib.parse import urlsplit

    original = page.viewport_size
    with tempfile.TemporaryDirectory() as folder:
        target = os.path.join(folder, 'clip.webm')
        subprocess.run(['ffmpeg', '-loglevel', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=160x90:r=5',
            '-t', '20', '-c:v', 'libvpx', '-deadline', 'realtime', '-cpu-used', '8', target],
            check=True, timeout=60)
        with open(target, 'rb') as file: clip = file.read()
    serve = ranged('video/webm', clip)
    state = {}
    writes = []
    def reset():
        half = episode('01', 'Harbor Lights', 3, 'Undertow', '2026-01-02T20:00:00Z')
        half.update(start=1500, hidden=False)
        state['resume'] = [half, dict(id='film', itemId='film', kind='movie', section='movies', title='Basalt',
            subtitle='2024', at='2026-01-01T20:00:00Z', start=60, duration=6000, transcode=False)]
        # Harbor Lights also has a next episode, which must not get a second card.
        state['next'] = [episode('02', 'Skyline', 5, 'Low Tide', '2026-01-03T20:00:00Z'),
                         episode('01', 'Harbor Lights', 4, 'Slack Water', '2026-01-01T20:00:00Z')]
        writes.clear()
    def mock(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=False, media=['movies', 'tv']))
        if path == 'user/resume' and route.request.method == 'PUT':
            body = route.request.post_data_json
            writes.append((body['id'], body['start'], body.get('hide')))
            show = next((e['itemId'] for e in state['resume'] + state['next'] if e['id'] == body['id']), None)
            for key in ('resume', 'next'):
                state[key] = [e for e in state[key] if e['itemId'] != show]
            return route.fulfill(status=204)
        if path in ('user/resume', 'user/next'):
            # The next episodes arrive last, but the row must still open at its first card.
            if path == 'user/next': time.sleep(0.3)
            return route.fulfill(json=state[path[5:]])
        return route.fallback()

    page.route('**/api/v1/**', mock)
    try:
        for width, scheme in ((390, 'dark'), (1280, 'light')):
            reset()
            page.emulate_media(color_scheme=scheme)
            page.set_viewport_size(dict(width=width, height=844))
            page.goto(f'http://127.0.0.1:43337/?qa=next-{width}#/')
            row = page.get_by_role('region', name='Continue playing')
            cards = row.locator('.home-continue')
            cards.first.wait_for()
            row.get_by_text('S02E05 · Low Tide').wait_for()
            assert row.get_by_role('list').evaluate('e => e.scrollLeft') == 0
            # Latest activity first, one card per show.
            assert cards.locator('strong').all_inner_texts() == ['Skyline', 'Harbor Lights', 'Basalt']
            fresh, half, film = cards.nth(0), cards.nth(1), cards.nth(2)
            assert fresh.get_by_text('Next episode', exact=True).is_visible()
            assert not fresh.locator('progress').count()
            assert half.locator('small').all_inner_texts() == ['S02E03 · Undertow', '20 min left']
            assert half.locator('progress').evaluate('p => p.value / p.max') == 1500 / 2700
            assert not half.get_by_text('Next episode').count()
            assert film.locator('small').all_inner_texts() == ['2024', '1 h 39 min left']
            assert page.evaluate('document.body.scrollWidth <= window.innerWidth')
            pill, cover = (fresh.locator(s).bounding_box() for s in ('.resume-next', '.catalog-cover'))
            assert pill['x'] >= cover['x'] and pill['x'] + pill['width'] <= cover['x'] + cover['width'], (pill, cover)
            assert pill['y'] >= cover['y'] and pill['y'] + pill['height'] <= cover['y'] + cover['height'], (pill, cover)

            # Everything works from the keyboard, and focus stays in the row.
            fresh.get_by_role('button', name='Play next episode Skyline S02E05 Low Tide').focus()
            page.keyboard.press('Tab')
            remove = fresh.get_by_role('button', name='Remove Skyline from Continue playing')
            assert remove.evaluate('e => e === document.activeElement')
            page.wait_for_function("getComputedStyle(document.activeElement).opacity === '1'")
            page.keyboard.press('Enter')
            page.wait_for_function("document.querySelectorAll('.home-continue').length === 2")
            assert writes == [('file-02-5', 0, True)], writes
            page.wait_for_function("document.activeElement.getAttribute('aria-label')?.startsWith('Resume Harbor Lights')")
            # Removing an unfinished episode takes the whole show away.
            row.get_by_role('button', name='Remove Harbor Lights from Continue playing').click()
            page.wait_for_function("document.querySelectorAll('.home-continue').length === 1")
            assert writes[-1] == ('file-01-3', 0, True), writes

            # Playing starts the next episode from its beginning.
            reset()
            def media(route):
                path = urlsplit(route.request.url).path
                if path.endswith('/info'):
                    return route.fulfill(json=dict(duration=20, container='video/webm', codecs=['vp8']))
                if path.endswith(('/subtitles', '/chapters')):
                    return route.fulfill(json=[])
                if path.endswith('/next'):
                    return route.fulfill(json=None)
                return serve(route)
            page.route('**/api/v1/playback/episode/**', media)
            page.goto(f'http://127.0.0.1:43337/?qa=play-{width}#/')
            page.get_by_role('button', name=re.compile('^Play next episode Skyline')).press('Enter')
            player = page.get_by_label('Media player')
            player.get_by_text('Low Tide', exact=True).wait_for()
            in_player(page, "m.src.endsWith('/file-02-5') && m.currentTime > 0 && m.currentTime < 10")
            player.get_by_role('button', name='Close player').click()
            player.wait_for(state='detached')
            page.unroute('**/api/v1/playback/episode/**', media)
    finally:
        page.unroute('**/api/v1/**', mock)
        page.emulate_media(color_scheme=None)
        page.set_viewport_size(original)
