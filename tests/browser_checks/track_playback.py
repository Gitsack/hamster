import io
import wave

def check_track_playback(page):
    # A local audio fixture keeps the transport running during navigation checks.
    audio = io.BytesIO()
    with wave.open(audio, 'wb') as output:
        output.setparams((1, 2, 8000, 0, 'NONE', 'uncompressed'))
        output.writeframes(bytes(160000))
    page.route('**/api/v1/tracks/files?*', lambda r:r.fulfill(json=[
        dict(title='Open Sea', artist='Daybreak', album='Coastline', albumId='album',id='fixture')]))
    page.route('**/api/v1/playback/stream/fixture*',lambda r:r.fulfill(
        content_type='audio/wav',body=audio.getvalue()))
    page.goto('http://127.0.0.1:43337/#/tools/tracks')
    page.locator('.library-collection .toolbar h1').get_by_text('Tracks',exact=True).wait_for()
    assert page.locator('.heading.subtabs > *').all_text_contents() == ['Albums','Artists','Tracks']
    assert not page.get_by_text('MusicBrainz',exact=True).count()
    assert page.locator('.library-collection').evaluate('el=>el.scrollWidth <= el.clientWidth+1')
    page.locator('.heading').get_by_role('link', name='Albums').click()
    page.locator('h1').get_by_text('Albums',exact=True).wait_for()
    page.locator('.heading').get_by_role('link', name='Artists').click()
    page.locator('h1').get_by_text('Artists',exact=True).wait_for()
    page.locator('.heading').get_by_role('link', name='Tracks').click()
    sort = page.get_by_label('Sort tracks')
    if page.evaluate("CSS.supports('appearance','base-select')"):
        sort.click()
        assert sort.evaluate("""el => el.matches(':open') &&
            getComputedStyle(el).appearance === 'base-select' &&
            el.options[0].getBoundingClientRect().width > 0""")
        page.keyboard.press('Escape')
    page.get_by_label('Search tracks').fill('Open Sea')
    page.get_by_role('button',name='Play Open Sea',exact=True).click()
    page.get_by_role('button',name='Pause',exact=True).wait_for()
    assert page.url.endswith('#/tools/tracks'),page.url
    assert page.get_by_label('Search tracks').input_value() == 'Open Sea'
    page.get_by_role('button',name='Close player').click()
    page.unroute('**/api/v1/tracks/files?*')
    page.unroute('**/api/v1/playback/stream/fixture*')
