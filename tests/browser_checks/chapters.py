import io
import wave

from player_helpers import ranged, saved_queue, in_player

def check_chapters(page):
    original = page.viewport_size
    page.set_viewport_size({'width': 1280, 'height': 845})
    audio = io.BytesIO()
    with wave.open(audio, 'wb') as output:
        output.setparams((1, 1, 8000, 0, 'NONE', 'uncompressed'))
        output.writeframes(bytes([128]) * 8000 * 120)
    routes = {
        '**/api/v1/playback/audiobook/chaptered': ranged('audio/wav', audio.getvalue()),
        '**/api/v1/playback/audiobook/chaptered/chapters': lambda r: r.fulfill(json=[
            dict(title='The Harbour', start=0, end=30), dict(title='Low Tide', start=30, end=60),
            dict(title='A chapter whose name is far too long for a phone, let alone for a small one', start=60, end=120)]),
    }
    for path, handler in routes.items(): page.route(path, handler)
    page.goto('http://127.0.0.1:43337/#/movies')
    saved_queue(page, dict(src='/api/v1/playback/audiobook/chaptered', kind='audio',
        title='The Orchard', subtitle='Eli Cole', duration=120))
    player = page.locator('.player')
    chapter = page.get_by_label('Chapter', exact=True)
    sleep = page.get_by_label('Sleep timer')
    following = page.get_by_role('button', name='Next chapter')
    chapter.wait_for()
    assert chapter.locator('option').all_text_contents()[1] == '2. Low Tide · 00:30'
    # A mark for each chapter but the first, at its place on the bar.
    assert page.locator('.chapter-marks i').evaluate_all('marks => marks.map(m => m.style.left)') == ['25%', '50%']
    chapter.select_option('1')
    in_player(page, 'm.currentTime >= 30 && m.currentTime < 40')
    assert 'Low Tide' in page.get_by_label('Playback position').get_attribute('aria-valuetext')
    following.click()
    in_player(page, 'm.currentTime >= 60')
    page.wait_for_function("document.querySelector('.chapters select').value === '2'")
    assert following.is_disabled()
    page.get_by_role('button', name='Previous chapter').click()
    in_player(page, 'm.currentTime >= 30 && m.currentTime < 40')
    page.keyboard.press('p')
    in_player(page, 'm.currentTime < 10')
    page.keyboard.press('n')
    in_player(page, 'm.currentTime >= 30')
    # Seeking past the end of the chapter does not end it. Playing past it does, once.
    sleep.select_option('chapter')
    chapter.select_option('2')
    in_player(page, 'm.currentTime >= 60.3 && !m.paused')
    page.evaluate("document.querySelector('.player audio').currentTime = 27.5")
    in_player(page, 'm.paused')
    assert 29 < page.evaluate("document.querySelector('.player audio').currentTime") < 32
    assert sleep.input_value() == ''
    page.get_by_role('button', name='Play', exact=True).click()
    in_player(page, 'm.currentTime > 31')
    for width in (390, 320):
        page.set_viewport_size({'width': width, 'height': 844})
        chapter.select_option('2')
        assert page.locator('.player .deck').evaluate('el => el.scrollWidth <= el.clientWidth')
        boxes = page.locator('.player .deck :is(button, label)').evaluate_all(
            'els => els.map(e => e.getBoundingClientRect()).map(b => [b.left, b.right])')
        assert all(left >= 0 and right <= width for left, right in boxes), boxes
    page.get_by_role('button', name='Close player').click()
    player.wait_for(state='detached')
    for path, handler in routes.items(): page.unroute(path, handler)
    page.set_viewport_size(original)
