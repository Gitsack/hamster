import base64
import io
import wave

def check_music_library(page):
    # Music opens on what the user can play, files titles under their first word
    # and plays whole albums and artists.
    audio = io.BytesIO()
    with wave.open(audio, 'wb') as output:
        output.setparams((1, 2, 8000, 0, 'NONE', 'uncompressed'))
        output.writeframes(bytes(160000))
    ids = {name: '00000000-0000-4000-8000-0000000000' + n for name, n in
           (('wall', 'a1'), ('baby', 'a2'), ('abbey', 'a3'), ('heroes', 'a4'), ('artist', 'b1'))}
    artist = dict(artistId=ids['artist'], artistName='Daybreak')
    albums = [dict(artist, id=ids['wall'], title='The Wall', trackCount=1, fileCount=1),
              dict(artist, id=ids['baby'], title='...Baby One More Time', trackCount=1, fileCount=1),
              dict(artist, id=ids['abbey'], title='Abbey Road', trackCount=1, fileCount=1),
              dict(artist, id=ids['heroes'], title='"Heroes"', trackCount=2, fileCount=0)]
    def album(route):
        row = next(a for a in albums if route.request.url.endswith('/'+a['id']))
        owned = row['fileCount'] > 0
        route.fulfill(json=dict(row,
            tracks=[dict(id='t-'+row['id'], title='Song '+row['id'], trackNumber=1, discNumber=1,
                         hasFile=owned, trackFileId='f-'+row['id'] if owned else None)],
            trackFiles=[dict(id='f-'+row['id'], path='01.flac', size=1)] if owned else []))
    streams = []
    def stream(route):
        streams.append(route.request.url.rsplit('/', 1)[1])
        route.fulfill(content_type='audio/wav', body=audio.getvalue())
    handlers = {
        'albums': lambda r: r.fulfill(json=albums),
        'albums/*': album,
        'artists/'+ids['artist']: lambda r: r.fulfill(json=dict(id=ids['artist'], name='Daybreak', monitored=True,
                                                        albums=albums)),
        'playback/stream/*': stream,
        'playback/artwork/*': lambda r: r.fulfill(content_type='image/png', body=base64.b64decode(
            'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=')),
    }
    for path, handler in handlers.items():
        page.route('**/api/v1/'+path, handler)
    try:
        # Forget the tab an earlier visit chose, after its view has unmounted.
        page.goto('http://127.0.0.1:43337/#/albums')
        page.evaluate("localStorage.removeItem('library.view.albums')")
        page.reload()
        tabs = page.get_by_role('group', name='Filter library')
        tabs.locator('[aria-pressed=true]').filter(has_text='Available').wait_for()
        # Opening the page is not a choice, so nothing is saved yet.
        assert page.evaluate("localStorage.getItem('library.view.albums')") is None
        titles = page.locator('.library-collection .movie strong')
        assert titles.all_text_contents() == ['Abbey Road', '...Baby One More Time', 'The Wall'], \
            titles.all_text_contents()
        tabs.get_by_role('button', name='All').click()
        titles.get_by_text('"Heroes"', exact=True).wait_for()
        assert titles.all_text_contents() == [
            'Abbey Road', '...Baby One More Time', '"Heroes"', 'The Wall'], titles.all_text_contents()
        # The chosen tab survives a reload.
        page.reload()
        tabs.locator('[aria-pressed=true]').filter(has_text='All').wait_for()
        # A saved Downloading tab from an earlier version falls back to the default.
        page.evaluate("""localStorage.setItem('library.view.albums', '{"group":"Downloading","filters":{}}')""")
        page.reload()
        tabs.locator('[aria-pressed=true]').filter(has_text='Available').wait_for()
        titles.get_by_text('The Wall', exact=True).click()
        dialog = page.locator('dialog[open]')
        dialog.get_by_role('button', name='Play all The Wall').click()
        page.get_by_role('button', name='Pause', exact=True).wait_for()
        assert streams == ['f-'+ids['wall']], streams
        page.get_by_role('button', name='Close player').click()
        page.goto('http://127.0.0.1:43337/#/artists/'+ids['artist'])
        page.locator('dialog[open]').get_by_role('button', name='Play all Daybreak').click()
        page.get_by_role('button', name='Pause', exact=True).wait_for()
        assert streams[-1] == 'f-'+ids['wall'], streams
        assert page.get_by_label('Play queue').locator('option').count() == 3
        page.get_by_role('button', name='Close player').click()
    finally:
        for path, handler in handlers.items():
            page.unroute('**/api/v1/'+path, handler)
        page.evaluate("localStorage.removeItem('library.view.albums')")
