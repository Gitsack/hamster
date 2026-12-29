import os
import re
import subprocess
import tempfile
from urllib.parse import unquote

from player_helpers import in_player, ranged

class Refused(tuple):
    """The refused download. The file ID in its address differs in every run."""
    def __eq__(self, other):
        return isinstance(other, tuple) and other[1] == 429 and other[0].endswith('/subtitles/search')
    __hash__ = tuple.__hash__

class SignIn(tuple):
    """The rejected sign-in."""
    def __eq__(self, other):
        return isinstance(other, tuple) and other[1] == 422 and other[0].endswith('/subtitles/account')
    __hash__ = tuple.__hash__

EXPECTED_ERRORS = [Refused(('/subtitles/search', 429)), SignIn(('/subtitles/account', 422))]

def check_subtitles(page):
    original = page.viewport_size
    with tempfile.TemporaryDirectory() as folder:
        target = os.path.join(folder, 'clip.webm')
        subprocess.run(['ffmpeg', '-loglevel', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=160x90:r=5',
            '-t', '60', '-c:v', 'libvpx', '-deadline', 'realtime', '-cpu-used', '8', target],
            check=True, timeout=60)
        with open(target, 'rb') as file: clip = file.read()

    # The file next to the fixture video plays through the real server, without a provider.
    page.locator('.movie').first.click()
    page.get_by_role('button', name=re.compile('^Subtitles for Silver River')).click()
    dialog = page.locator('dialog:has(.subtitle-dialog)')
    dialog.get_by_text('English', exact=True).wait_for()
    dialog.get_by_text('Next to the file').wait_for()
    dialog.get_by_text('appear here by themselves').wait_for()
    assert not dialog.get_by_role('heading', name='Find subtitles').count()
    real = page.evaluate(r"""async () => {
        const src = performance.getEntriesByType('resource').map(r => r.name).find(n => /movie\/[^/]+\/subtitles$/.test(n))
        const track = (await (await fetch(src)).json()).find(t => t.source === 'sidecar')
        return (await fetch(src + '/' + encodeURIComponent(track.id))).text()
    }""")
    assert real.startswith('WEBVTT') and 'Open the gate' in real, real
    page.keyboard.press('Escape')
    dialog.wait_for(state='detached')

    tracks = [dict(id='2', source='embedded', language='en', label='Commentary', forced=False,
                   hearingImpaired=False, offset=0)]
    found = [
        dict(id='a', language='de', release='Silver.River.2022.1080p', match='release',
             hearingImpaired=False, forced=False, track=None),
        dict(id='b', language='de', release='Silver.River.2022.HDTV', match='title',
             hearingImpaired=True, forced=True, translated=True, track=None),
    ]
    saved = []
    def add(route):
        if route.request.method == 'GET':
            return route.fulfill(json=dict(results=found))
        id = route.request.post_data_json['id']
        if id == 'b':
            return route.fulfill(status=429, json=dict(error="Your downloads from Example are used up for today. More in about 2 hours."))
        track = 'added:' + id
        found[0]['track'] = track
        tracks.insert(0, dict(id=track, source='added', language='de', label='x', forced=False,
                              hearingImpaired=False, offset=0))
        route.fulfill(json=dict(track=track, quota=dict(remaining=1, total=20)))
    signed = dict(username=None, quota=None)
    def account(route):
        if route.request.method == 'POST':
            body = route.request.post_data_json
            if body['password'] != 'right':
                return route.fulfill(status=422, json=dict(error='Example did not accept this username and password.'))
            signed.update(username=body['username'], quota=dict(remaining=2, total=20))
        if route.request.method == 'DELETE':
            signed.update(username=None, quota=None)
            return route.fulfill(status=204)
        route.fulfill(json=signed)
    def one(route):
        path = unquote(route.request.url)
        if path.endswith('/timing'):
            saved.append(route.request.post_data_json['offset'])
            return route.fulfill(status=204)
        route.fulfill(content_type='text/vtt', body='WEBVTT\n\n00:00:10.000 --> 00:00:12.000\nOpen the gate\n')
    movie = '/api/v1/playback/movie/[0-9a-f-]{36}'
    for path, handler in [
        (re.compile(movie + r'(\?.*)?$'), ranged('video/webm', clip)),
        (re.compile(movie + '/info$'), lambda r: r.fulfill(json=dict(duration=60, container='video/webm', codecs=['vp8']))),
        (re.compile(movie + '/subtitles$'), lambda r: r.fulfill(json=tracks)),
        (re.compile(movie + '/subtitles/(?!search).+'), one),
        (re.compile(movie + '/subtitles/search'), add),
        ('**/api/v1/subtitles/account', account),
        ('**/api/v1/subtitles/options', lambda r: r.fulfill(json=dict(preferred=['de', 'en'],
            languages=['de', 'en', 'fr'], writable=True, provider=dict(name='Example', url='https://example.org'), sharedDevice=False, canAdd=True, canSetUp=False))),
    ]: page.route(path, handler)
    page.goto('http://127.0.0.1:43337/?qa=subtitles#/movies')
    page.locator('.movie').first.click()
    page.get_by_text('No German subtitles', exact=True).wait_for()
    # Opened from the line below the controls, which keep to one row on phones.
    for width in (390, 360):
        page.set_viewport_size({'width': width, 'height': 845})
        tops = page.locator('.detail-controls button').evaluate_all(
            'all => all.map(b => b.getBoundingClientRect()).filter(r => r.width).map(r => (r.top + r.bottom) / 2)')
        assert max(tops) - min(tops) < 2, (width, tops)
    for width in (390, 320, 1280):
        page.set_viewport_size({'width': width, 'height': 845})
        right = page.locator('.detail-controls button').evaluate_all(
            'all => Math.max(...all.map(b => b.getBoundingClientRect().right))')
        assert right <= width, (width, right)
    page.get_by_role('button', name='Subtitles for Silver River. No German subtitles').click()
    credit = dialog.get_by_text('Subtitles provided by Example')
    credit.wait_for()
    assert credit.get_by_role('link', name='Example').get_attribute('href') == 'https://example.org'
    rows = dialog.get_by_role('region', name='Find subtitles').locator('li')
    assert 'Same release' in rows.nth(0).inner_text()
    assert 'Hearing impaired' in rows.nth(1).inner_text() and 'Forced' in rows.nth(1).inner_text()
    assert 'Machine translated' in rows.nth(1).inner_text()
    # Results show without an account. Adding one asks for it, once.
    form = dialog.get_by_role('form', name='Sign in to Example')
    assert not form.count()
    rows.nth(0).get_by_role('button', name=re.compile('^Add')).click()
    form.wait_for()
    name, secret = form.get_by_label('Username'), form.get_by_label('Password')
    # Browsers must not offer the Hamster password here.
    assert [name.get_attribute('autocomplete'), secret.get_attribute('autocomplete')] == ['off', 'new-password']
    assert name.evaluate('e => e === document.activeElement')
    name.fill('river'); secret.fill('wrong')
    form.get_by_role('button', name='Sign in and add').click()
    form.get_by_text('did not accept').wait_for()
    for width in (1280, 390, 320):
        page.set_viewport_size({'width': width, 'height': 845})
        assert dialog.evaluate('d => d.scrollWidth <= d.clientWidth')
    page.set_viewport_size({'width': 1280, 'height': 845})
    form.get_by_role('button', name='Cancel').click()
    form.wait_for(state='detached')
    page.keyboard.press('Escape')
    dialog.wait_for(state='detached')

    page.get_by_role('button', name=re.compile('^Play( from beginning)? Silver River$')).click()
    page.get_by_role('button', name='Pause', exact=True).wait_for()
    in_player(page, 'm.currentTime > 0')
    player = page.locator('.player')
    button = player.get_by_role('button', name='Subtitles', exact=True)
    menu = player.locator('.cc-menu')
    button.click()
    menu.get_by_text('No German subtitles').wait_for()
    assert not menu.get_by_role('group', name='Subtitle timing').count()
    # Escape closes the menu and leaves the video open.
    page.keyboard.press('Escape')
    menu.wait_for(state='hidden')
    assert player.evaluate("p => p.classList.contains('expanded')")
    button.click()
    menu.get_by_role('button', name='Find subtitles').click()
    before = page.evaluate("document.querySelector('.player video').currentTime")
    source = page.evaluate("document.querySelector('.player video').src")
    # Typing in the form must not reach the player: space would pause, F would go full screen.
    rows.nth(1).get_by_role('button', name=re.compile('^Add')).click()
    name.press_sequentially('f m'); assert name.input_value() == 'f m'
    name.fill('river'); secret.fill('right')
    # Signing in goes on with the chosen result.
    form.get_by_role('button', name='Sign in and add').click()
    dialog.get_by_text('used up for today. More in about 2 hours').wait_for()
    # One tap adds and shows it, while the video keeps playing from the same source.
    rows.nth(0).get_by_role('button', name=re.compile('^Add')).click()
    rows.nth(0).get_by_text('Added', exact=True).wait_for()
    dialog.get_by_text('Signed in as river · 1 of 20 downloads left today').wait_for()
    dialog.get_by_role('button', name='Sign out').click()
    dialog.get_by_text('Signed in as river').wait_for(state='detached')
    page.keyboard.press('Escape')
    dialog.wait_for(state='detached')
    assert player.evaluate("p => p.classList.contains('expanded')")
    in_player(page, "m.textTracks.length === 1 && m.textTracks[0].mode === 'showing' && m.textTracks[0].cues?.length === 1")
    assert page.evaluate("document.querySelector('.player video').src") == source
    assert page.evaluate("document.querySelector('.player video').currentTime") > before
    button.click()
    assert menu.get_by_role('radio', name=re.compile('German')).is_checked()
    assert not menu.get_by_text('No German subtitles').count()
    cue = "[m.textTracks[0].cues[0].startTime, m.textTracks[0].cues[0].endTime].map(t => t.toFixed(1)).join()"
    in_player(page, cue + " === '10.0,12.0'")
    menu.get_by_role('button', name='Show 1 second later').click()
    menu.get_by_role('button', name='Show 1 second later').click()
    menu.get_by_role('button', name='Show 0.1 seconds earlier').click()
    menu.get_by_text('1.9 s later').wait_for()
    in_player(page, cue + " === '11.9,13.9'")
    page.evaluate("document.querySelector('.player video').currentTime = 12.5")
    in_player(page, "m.textTracks[0].activeCues.length === 1")
    page.wait_for_timeout(900)
    assert saved == [1900], saved
    # Captions stay readable above the open menu.
    in_player(page, '''typeof m.textTracks[0].cues[0].line === 'number' && (() => {
        const v = m.getBoundingClientRect(), menu = document.querySelector('.cc-menu').getBoundingClientRect()
        const text = Math.min(v.width, v.height) * 0.12
        return v.top + v.height * m.textTracks[0].cues[0].line / 100 + text <= menu.top
    })()''')
    menu.get_by_role('button', name='Reset').click()
    in_player(page, cue + " === '10.0,12.0'")
    page.wait_for_timeout(900)
    assert saved == [1900, 0], saved
    page.keyboard.press('Escape')
    in_player(page, "m.textTracks[0].cues[0].line === 'auto'")
    for width in (390, 320):
        page.set_viewport_size({'width': width, 'height': 700})
        button.click()
        box = menu.bounding_box()
        assert box['x'] >= 0 and box['x'] + box['width'] <= width and box['y'] >= 0, box
        assert menu.evaluate('m => m.scrollWidth <= m.clientWidth')
        assert page.locator('.player .deck').evaluate('el => el.scrollWidth <= el.clientWidth')
        page.keyboard.press('Escape')
    page.get_by_role('button', name='Close player').click()
    player.wait_for(state='detached')
    page.evaluate("Object.keys(localStorage).filter(k => /^(player|hamster.playback)/.test(k)).forEach(k => localStorage.removeItem(k))")
    page.set_viewport_size(original)
