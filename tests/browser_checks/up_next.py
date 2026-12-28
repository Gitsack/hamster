import os
import re
import subprocess
import tempfile

from player_helpers import ranged, saved_queue, in_player

def check_up_next(page):
    original = page.viewport_size
    page.set_viewport_size({'width': 1280, 'height': 845})
    with tempfile.TemporaryDirectory() as folder:
        target = os.path.join(folder, 'clip.webm')
        subprocess.run(['ffmpeg', '-loglevel', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=160x90:r=5',
            '-t', '30', '-c:v', 'libvpx', '-deadline', 'realtime', '-cpu-used', '8', target],
            check=True, timeout=60)
        with open(target, 'rb') as file: clip = file.read()
    routes = {
        re.compile(r'.*/api/v1/playback/episode/up[12]$'): ranged('video/webm', clip),
        '**/api/v1/playback/episode/*/info': lambda r: r.fulfill(json={
            'duration': 30, 'container': 'video/webm', 'codecs': ['vp8']}),
        '**/api/v1/playback/episode/*/subtitles': lambda r: r.fulfill(json=[]),
        '**/api/v1/playback/episode/*/chapters': lambda r: r.fulfill(json=[]),
        '**/api/v1/playback/episode/up1/next': lambda r: r.fulfill(json=dict(
            id='up2', title='Low Tide', show='Skyline', season='Season 2', art=None, duration=1800)),
        '**/api/v1/playback/episode/up2/next': lambda r: r.fulfill(json=None),
    }
    for path, handler in routes.items(): page.route(path, handler)
    page.goto('http://127.0.0.1:43337/#/movies')
    player = page.locator('.player')
    card = player.get_by_label('Next episode')
    autoplay = card.get_by_label('Autoplay')
    def start():
        if player.count():
            page.get_by_role('button', name='Close player').click()
            player.wait_for(state='detached')
        # An episode resumed on its own learns from the server what comes next.
        saved_queue(page, dict(src='/api/v1/playback/episode/up1', kind='video', title='Pilot', subtitle='Skyline · Season 1'))
        in_player(page, 'm.duration === 30 && m.currentTime > 0')
        page.get_by_label('Play queue').wait_for()
        assert not card.count()
    def jump(position):
        page.evaluate("at => { document.querySelector('.player video').currentTime = at }", position)

    start()
    jump(22)
    card.get_by_text('Low Tide', exact=True).wait_for()
    card.get_by_text('Skyline · Season 2', exact=True).wait_for()
    card.get_by_text(re.compile(r'^in \d s$')).wait_for()
    assert autoplay.is_checked()
    # Cancelling keeps this episode on screen. Going back offers the next one again.
    card.get_by_role('button', name='Cancel').click()
    card.wait_for(state='detached')
    jump(29.5)
    in_player(page, 'm.ended')
    page.wait_for_timeout(300)
    assert player.locator('strong').first.inner_text() == 'Pilot' and not card.count()
    page.get_by_role('button', name='Play', exact=True).click()
    in_player(page, 'm.currentTime > 0 && m.currentTime < 10 && !m.paused')
    jump(22)
    card.wait_for()
    # Without autoplay the card waits, also after a reload.
    autoplay.uncheck()
    card.get_by_role('button', name='Hide').wait_for()
    start()
    jump(29.5)
    in_player(page, 'm.ended')
    card.wait_for()
    assert not autoplay.is_checked() and player.get_by_label('Play queue').input_value() == '0'
    for width in (390, 320):
        page.set_viewport_size({'width': width, 'height': 844})
        box = card.bounding_box()
        assert box['x'] >= 0 and box['x'] + box['width'] <= width, box
        assert box['y'] + box['height'] <= player.locator('.now-playing').bounding_box()['y'], box
        assert card.evaluate('el => el.scrollWidth <= el.clientWidth')
    page.set_viewport_size({'width': 1280, 'height': 845})
    card.get_by_role('button', name='Play now').click()
    page.wait_for_function("document.querySelector('.player [aria-label=\"Play queue\"]').value === '1'")
    # With autoplay the next one starts by itself. The last one has no card.
    page.evaluate("localStorage.removeItem('player.autoplay')")
    start()
    jump(29)
    page.wait_for_function("document.querySelector('.player [aria-label=\"Play queue\"]').value === '1'")
    in_player(page, "m.src.endsWith('/up2') && m.currentTime > 0 && !m.paused")
    jump(25)
    in_player(page, 'm.currentTime > 25.3')
    assert not card.count()
    page.get_by_role('button', name='Close player').click()
    player.wait_for(state='detached')
    for path, handler in routes.items(): page.unroute(path, handler)
    page.evaluate("Object.keys(localStorage).filter(k => /^(player|hamster.playback)/.test(k)).forEach(k => localStorage.removeItem(k))")
    page.set_viewport_size(original)
