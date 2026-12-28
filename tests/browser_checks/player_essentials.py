import io
import os
import re
import subprocess
import tempfile
import wave

from player_helpers import ranged

def check_player_essentials(page):
    original = page.viewport_size
    page.set_viewport_size({'width': 1280, 'height': 845})
    audio = io.BytesIO()
    with wave.open(audio, 'wb') as output:
        output.setparams((1, 1, 8000, 0, 'NONE', 'uncompressed'))
        output.writeframes(bytes([128]) * 8000 * 120)
    # FFmpeg writes the index needed for seeking only to a real file.
    with tempfile.TemporaryDirectory() as folder:
        target = os.path.join(folder, 'clip.webm')
        subprocess.run(['ffmpeg', '-loglevel', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=160x90:r=5',
            '-t', '60', '-c:v', 'libvpx', '-deadline', 'realtime', '-cpu-used', '8', target],
            check=True, timeout=60)
        with open(target, 'rb') as file: clip = file.read()
    cover = 'https://image.tmdb.org/t/p/w500/fixture.jpg'
    songs = [dict(title=title, artist='Daybreak', album='Coastline', albumId='album', id=id,
                  duration=120, coverUrl=cover) for title, id in (('Open Sea', 'essentials1'), ('Low Tide', 'essentials2'))]
    movie = re.compile(r'.*/api/v1/playback/movie/[0-9a-f-]{36}(\?.*)?$')
    routes = {
        '**/api/v1/tracks/files?*': lambda r: r.fulfill(json=songs),
        '**/api/v1/artwork?*': lambda r: r.fulfill(content_type='image/svg+xml',
            body='<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>'),
        '**/api/v1/playback/stream/essentials*': ranged('audio/wav', audio.getvalue()),
        '**/api/v1/playback/audiobook/essentials': ranged('audio/wav', audio.getvalue()),
        '**/api/v1/playback/audiobook/essentials/chapters': lambda r: r.fulfill(json=[]),
        movie: ranged('video/webm', clip),
        '**/api/v1/playback/movie/*/info': lambda r: r.fulfill(json={
            'duration': 60, 'container': 'video/webm', 'codecs': ['vp8']}),
    }
    for path, handler in routes.items(): page.route(path, handler)

    player = page.locator('.player')
    pause = page.get_by_role('button', name='Pause', exact=True)
    play = player.get_by_role('button', name='Play', exact=True)
    speed = page.get_by_label('Playback speed')
    sleep = page.get_by_label('Sleep timer')
    def media(value): return page.evaluate("document.querySelector('.player :is(audio,video)')." + value)
    def until(value): page.wait_for_function("(() => { const m = document.querySelector('.player :is(audio,video)'); return " + value + " })()")
    def watch():
        # The page cannot read its own handlers back, so keep the ones it registers.
        page.evaluate("""() => {
            window.actions = {}
            const session = navigator.mediaSession
            session.setActionHandler = (name, handler) => { window.actions[name] = handler }
            session.setPositionState = state => { window.positionState = state }
        }""")
    def metadata():
        return page.evaluate("""() => { const m = navigator.mediaSession.metadata
            return m && [m.title, m.artist, m.album, m.artwork.map(a => a.src)] }""")

    page.goto('http://127.0.0.1:43337/#/tools/tracks')
    page.evaluate("Object.keys(localStorage).filter(k => /^(player|hamster.playback)/.test(k)).forEach(k => localStorage.removeItem(k))")
    page.reload()
    watch()
    page.get_by_role('button', name='Play Open Sea', exact=True).click()
    pause.wait_for()
    title, artist, album, artwork = metadata()
    assert [title, artist, album] == ['Open Sea', 'Daybreak', 'Coastline'], metadata()
    assert len(artwork) == 1 and '/api/v1/artwork?url=https%3A%2F%2Fimage.tmdb.org' in artwork[0], artwork
    # Music has no speed. One track has nothing to skip to.
    assert not speed.count()
    assert page.evaluate("!actions.previoustrack && !actions.nexttrack")

    # Space pauses even though the mouse left the focus on the Play button of the row.
    page.keyboard.press('Space')
    play.wait_for()
    page.keyboard.press('Space')
    pause.wait_for()
    page.keyboard.press('m')
    until('m.muted')
    # Typing is never a shortcut.
    search = page.get_by_label('Search tracks')
    search.press_sequentially('m jl')
    assert search.input_value() == 'm jl' and media('muted') and media('currentTime') < 9
    search.fill('')
    search.blur()
    page.keyboard.press('m')
    until('!m.muted')
    page.keyboard.press('l')
    page.keyboard.press('l')
    until('m.currentTime >= 20')
    page.keyboard.press('j')
    until('m.currentTime < 19')
    # Arrows belong to the page until the player has the focus.
    page.keyboard.press('ArrowRight')
    page.wait_for_timeout(300)
    assert media('currentTime') < 15, media('currentTime')
    player.focus()
    page.keyboard.press('ArrowRight')
    until('m.currentTime >= 15')
    page.keyboard.press('ArrowLeft')
    until('m.currentTime < 15')

    # The system's own media controls.
    page.evaluate("actions.seekto({ seekTime: 60 })")
    until('m.currentTime >= 60')
    page.evaluate("actions.seekforward({})")
    until('m.currentTime >= 70')
    page.evaluate("actions.seekbackward({ seekOffset: 30 })")
    until('m.currentTime < 50')
    page.wait_for_function("positionState.duration === 120 && positionState.playbackRate === 1 && positionState.position >= 40")
    page.evaluate("actions.pause()")
    play.wait_for()
    assert page.evaluate("navigator.mediaSession.playbackState") == 'paused'
    page.evaluate("actions.play()")
    pause.wait_for()

    # Sleep at the end of the track keeps the queue from moving on, once.
    page.get_by_role('button', name='Add to queue Low Tide').click()
    page.wait_for_function("!!actions.nexttrack")
    sleep.select_option('end')
    page.evaluate("actions.seekto({ seekTime: 119.5 })")
    until('m.ended')
    play.wait_for()
    assert sleep.input_value() == '' and metadata()[0] == 'Open Sea'
    page.evaluate("actions.nexttrack()")
    pause.wait_for()
    assert metadata()[0] == 'Low Tide'
    # The timer survives a track change and pauses when its time has come.
    sleep.select_option('15')
    page.evaluate("actions.previoustrack()")
    pause.wait_for()
    assert metadata()[0] == 'Open Sea' and sleep.input_value() == '15'
    page.evaluate("(() => { const now = Date.now; Date.now = () => now() + 14 * 60000 })()")
    player.get_by_text('1 min', exact=True).wait_for()
    assert not media('paused')
    page.evaluate("(() => { const now = Date.now; Date.now = () => now() + 60000 })()")
    play.wait_for()
    assert media('paused') and sleep.input_value() == ''
    page.get_by_role('button', name='Close player').click()
    player.wait_for(state='detached')
    assert metadata() is None

    # An audiobook keeps its speed across a reload, and a video has its own.
    page.evaluate("""async cover => {
        const me = await (await fetch('/api/v1/me')).json()
        localStorage.setItem('hamster.playback.v1.' + me.id, JSON.stringify({updated: Date.now(), recent: [],
            queue: {index: 0, tracks: [{src: '/api/v1/playback/audiobook/essentials', kind: 'audio',
                title: 'The Orchard', subtitle: 'Read by Ada', artist: 'Eli Cole', duration: 120, art: cover}]}}))
    }""", cover)
    def resume():
        page.reload()
        page.get_by_role('button', name=re.compile('^Resume')).click()
        pause.wait_for()
    resume()
    assert media('playbackRate') == 1
    speed.select_option('1.5')
    until('m.playbackRate === 1.5')
    resume()
    assert media('playbackRate') == 1.5 and speed.input_value() == '1.5'
    title, artist, album, artwork = metadata()
    assert [title, artist] == ['The Orchard', 'Eli Cole'] and len(artwork) == 1, metadata()
    page.get_by_role('button', name='Close player').click()

    page.goto('http://127.0.0.1:43337/#/movies')
    page.locator('.movie').first.click()
    page.get_by_role('button', name=re.compile('^Play( from beginning)? Silver River$')).click()
    pause.wait_for()
    assert media('playbackRate') == 1
    # An open video takes the arrows without a click. Changing the source keeps the speed.
    page.keyboard.press('ArrowRight')
    until('m.currentTime >= 5')
    speed.select_option('2')
    until('m.playbackRate === 2')
    assert not sleep.count()
    player.focus()
    page.keyboard.press('f')
    page.wait_for_function("document.fullscreenElement?.matches('.player')")
    # The controls step aside while it plays and come back with a key.
    page.locator('.player[data-idle=true]').wait_for()
    page.keyboard.press('m')
    page.locator('.player[data-idle=false]').wait_for()
    page.keyboard.press('f')
    page.wait_for_function("!document.fullscreenElement")
    for width in (390, 320):
        page.set_viewport_size({'width': width, 'height': 844})
        assert page.locator('.player .deck').evaluate('el => el.scrollWidth <= el.clientWidth')
        boxes = page.locator('.player .deck :is(button, label)').evaluate_all(
            'els => els.map(e => e.getBoundingClientRect()).map(b => [b.left, b.right])')
        assert all(left >= 0 and right <= width for left, right in boxes), boxes
        fullscreen = page.get_by_role('button', name='Full screen', exact=True)
        fullscreen.click()
        page.wait_for_function("document.fullscreenElement")
        page.get_by_role('button', name='Exit full screen').click()
        page.wait_for_function("!document.fullscreenElement")
    page.get_by_role('button', name='Close player').click()
    player.wait_for(state='detached')
    for path, handler in routes.items(): page.unroute(path, handler)
    page.evaluate("Object.keys(localStorage).filter(k => /^(player|hamster.playback)/.test(k)).forEach(k => localStorage.removeItem(k))")
    page.set_viewport_size(original)
