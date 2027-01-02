import re
import subprocess
from urllib.parse import parse_qs, urlparse

EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/user/' + path, 404) for path in ('resume', 'resume', 'watched')]

def check_auto_transcode(page):
    # The seeded movie is HEVC with AC-3 audio in Matroska. Chromium decodes
    # neither stream, so playback must transcode without asking.
    requests = []
    def record(request):
        if '/api/v1/playback/' in request.url: requests.append(request.url)
    page.on('request', record)
    note = page.get_by_text('Compatible quality for this browser', exact=True)
    pause = page.get_by_role('button', name='Pause', exact=True)
    def direct():
        return [u for u in requests if re.search(r'/playback/movie/[0-9a-f-]{36}$', u)]
    def transcoded():
        return [u for u in requests if 'transcode=1' in u or u.endswith('/playback/hls')]
    def open_movie():
        requests.clear()
        page.goto('http://127.0.0.1:43337/#/movies')
        page.locator('.movie').first.click()
        page.locator('dialog h3').get_by_text('Silver River', exact=True).wait_for()
    def close():
        page.get_by_role('button', name='Close player').click()
        page.locator('.player').wait_for(state='detached')

    open_movie()
    page.get_by_role('button', name=re.compile('^Play( from beginning)? Silver River$')).click()
    note.wait_for()
    pause.wait_for()
    assert not direct(), requests
    assert transcoded(), requests
    assert not page.locator('.player [role=alert]').count()
    # The manual switch stays available.
    quality = page.get_by_label('Quality', exact=True)
    assert quality.input_value() == 'compatible'
    close()

    # Without codec details direct play is tried, fails, and transcodes once at
    # the saved position.
    src = urlparse(next(u for u in requests if u.endswith('/info'))).path.removesuffix('/info')
    page.route('**/api/v1/playback/movie/*/info', lambda r: r.fulfill(
        json={'duration': 6, 'container': 'video/x-matroska', 'codecs': None}))
    page.evaluate('''async src => {
        const me = await (await fetch('/api/v1/me')).json()
        localStorage.setItem('hamster.playback.v1.' + me.id, JSON.stringify({updated: Date.now(),
            recent: [{src, start: 2, transcode: false, updated: Date.now() + 60000}]}))
    }''', src)
    page.reload()
    open_movie()
    page.get_by_role('button', name=re.compile('^Resume Silver River at')).click()
    note.wait_for()
    pause.wait_for()
    assert direct(), requests
    assert len(transcoded()) == 1, requests
    progressive = [u for u in transcoded() if 'transcode=1' in u]
    if progressive:
        assert parse_qs(urlparse(progressive[0]).query)['start'] == ['2'], progressive
    assert float(page.get_by_label('Playback position').input_value()) >= 1.9
    assert not page.locator('.player [role=alert]').count()
    close()
    page.unroute('**/api/v1/playback/movie/*/info')

    # A file this browser decodes plays directly, with no note.
    playable = subprocess.run(['ffmpeg', '-loglevel', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=160x90:r=10',
        '-f', 'lavfi', '-i', 'sine', '-t', '6', '-c:v', 'libvpx-vp9', '-c:a', 'libopus', '-f', 'matroska', '-'],
        capture_output=True, check=True, timeout=60).stdout
    def serve(route):
        if urlparse(route.request.url).query: return route.abort()
        # Chromium only seeks when the server answers ranges.
        first = int(re.match(r'bytes=(\d+)', route.request.headers.get('range', 'bytes=0-'))[1])
        route.fulfill(status=206, content_type='video/x-matroska', body=playable[first:], headers={
            'Accept-Ranges': 'bytes', 'Content-Range': f'bytes {first}-{len(playable) - 1}/{len(playable)}'})
    page.route(re.compile(r'.*/api/v1/playback/movie/[0-9a-f-]{36}(\?.*)?$'), serve)
    page.route('**/api/v1/playback/movie/*/info', lambda r: r.fulfill(json={
        'duration': 6, 'container': 'video/x-matroska', 'codecs': ['vp09.00.40.08', 'opus']}))
    marks = []
    def record_mark(route):
        if route.request.method != 'PUT': return route.fulfill(json=[])
        marks.append(route.request.post_data_json)
        route.fulfill(status=204)
    page.route('**/api/v1/user/resume', record_mark)
    page.route('**/api/v1/capabilities', lambda r: r.fulfill(json={
        'writable': True, 'jobs': False, 'media': ['movies', 'tv', 'music', 'books']}))
    page.reload()
    open_movie()
    page.get_by_role('button', name=re.compile('^Play( from beginning)? Silver River$')).click()
    pause.wait_for()
    assert page.locator('video').evaluate('v => v.videoWidth') == 160
    assert not transcoded(), requests
    assert not note.count()
    assert quality.input_value() == 'original'
    # Reports carry the measured length, so the server can mark a finished film.
    for _ in range(60):
        if marks and marks[-1]['start'] >= marks[-1].get('duration', 99) * 0.9: break
        page.wait_for_timeout(250)
    assert marks[-1]['kind'] == 'movie' and 5.9 < marks[-1]['duration'] < 6.2, marks
    assert marks[-1]['start'] >= marks[-1]['duration'] * 0.9, marks
    close()
    # Closing the player during the credits must not bring the position back.
    open_movie()
    page.get_by_role('button', name='Play Silver River', exact=True).wait_for()
    assert not page.get_by_role('button', name=re.compile('^Resume Silver River')).count()
    # A mark made by hand while the player is paused outlives closing it.
    seen = []
    def record_watched(route):
        if route.request.method != 'PUT':
            return route.fulfill(json={'movies': [{'id': i, 'watchedAt': '2026-01-01T00:00:00Z'} for i in seen], 'shows': []})
        body = route.request.post_data_json
        seen[:] = body['ids'] if body['watched'] else []
        route.fulfill(status=204)
    page.route('**/api/v1/user/watched', record_watched)
    page.reload()
    video = page.locator('video')
    for action, opposite in (('watched', 'unwatched'), ('unwatched', 'watched')):
        open_movie()
        page.get_by_role('button', name='Play Silver River', exact=True).click()
        page.wait_for_function("document.querySelector('video')?.currentTime > 1.2")
        pause.click()
        page.wait_for_function("document.querySelector('video').paused")
        page.wait_for_timeout(300)
        assert marks[-1]['start'] > 1, marks
        page.get_by_role('button', name='Minimize video').click()
        open_movie()
        page.get_by_role('button', name=f'Mark Silver River {action}', exact=True).click()
        page.get_by_role('button', name=f'Mark Silver River {opposite}', exact=True).wait_for()
        page.keyboard.press('Escape')
        page.locator('dialog[open]').wait_for(state='detached')
        # Moving a paused player is not playing it.
        before = len(marks)
        video.evaluate('v => { v.currentTime = 2 }')
        page.wait_for_timeout(300)
        assert video.evaluate('v => v.paused && v.currentTime') == 2
        if action == 'unwatched':
            # Playing on is, so the position counts again.
            video.evaluate('v => v.play()')
            page.wait_for_function("document.querySelector('video').currentTime > 2.3")
        close()
        page.wait_for_timeout(300)
        if action == 'watched':
            assert len(marks) == before, marks[before:]
            assert not page.evaluate('''Object.keys(localStorage).filter(k => k.startsWith('hamster.playback'))
                .some(k => JSON.parse(localStorage[k]).recent.length)''')
        else:
            assert len(marks) > before and marks[-1]['start'] > 2, marks
    open_movie()
    page.get_by_role('button', name=re.compile('^Play( from beginning)? Silver River$')).click()
    pause.wait_for()
    # Choosing a quality by hand converts the file without the automatic note.
    quality.select_option('compatible')
    page.wait_for_function("document.querySelector('.player [aria-label=Quality]').value === 'compatible'")
    assert transcoded(), requests
    assert not note.count()
    close()
    # The title was taken out of the library meanwhile. The player says which place was not
    # saved, does not ask again, and the message outlives it. A mark by hand says so too.
    refused, proxy = [], [1]
    gone = 'This title is no longer in the library. Nothing was saved.'
    def refuse(route):
        if route.request.method != 'PUT': return route.fulfill(json=[] if 'resume' in route.request.url else dict(movies=[], shows=[]))
        # The first answer is from a proxy without a server behind it. That proves nothing.
        if proxy and proxy.pop(): return route.fulfill(status=404, body='404 page not found')
        refused.append(route.request.url)
        route.fulfill(status=404, json=dict(error=gone))
    page.route(re.compile(r'/api/v1/user/(resume|watched)$'), refuse)
    page.reload()
    open_movie()
    page.get_by_role('button', name=re.compile('^Play( from beginning)? Silver River$')).click()
    lost = page.get_by_role('alert').filter(has_text='“Silver River” is no longer in the library. Your place at 00:0')
    lost.wait_for()
    video.evaluate('v => v.pause()')
    for width, scheme in ((320, 'dark'), (1280, 'light')):
        page.set_viewport_size(dict(width=width, height=844))
        page.emulate_media(color_scheme=scheme)
        box = lost.bounding_box()
        assert box['x'] >= 0 and box['x'] + box['width'] <= width, box
        assert lost.evaluate('''e => { const b = e.getBoundingClientRect()
            return e.contains(document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)) }''')
    close()
    page.wait_for_timeout(300)
    assert len(refused) == 1, refused
    lost.get_by_role('button', name='Dismiss message').click()
    lost.wait_for(state='detached')
    open_movie()
    page.get_by_role('button', name='Mark Silver River watched', exact=True).click()
    page.get_by_role('alert').get_by_text(gone).wait_for()
    page.get_by_role('button', name='Mark Silver River watched', exact=True).wait_for()
    page.keyboard.press('Escape')
    page.unroute(re.compile(r'/api/v1/user/(resume|watched)$'), refuse)
    page.unroute('**/api/v1/user/watched', record_watched)
    page.unroute('**/api/v1/capabilities')
    page.unroute('**/api/v1/user/resume', record_mark)
    page.unroute(re.compile(r'.*/api/v1/playback/movie/[0-9a-f-]{36}(\?.*)?$'))
    page.unroute('**/api/v1/playback/movie/*/info')
    page.evaluate("Object.keys(localStorage).filter(k => k.startsWith('hamster.playback')).forEach(k => localStorage.removeItem(k))")
    page.remove_listener('request', record)
