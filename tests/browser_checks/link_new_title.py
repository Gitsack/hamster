EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/imports/new-title/confirm', 409)]

def check_link_new_title(page):
    """Link a library file whose title is missing: find it, review, cancel, fail, retry, confirm."""
    from urllib.parse import parse_qs, urlsplit

    root = dict(id='00000000-0000-0000-0000-0000000000e1', name='Films', media='movies')
    music = dict(id='00000000-0000-0000-0000-0000000000e2', name='Music', media='music')
    path_on_disk = 'Brass Weather (2009)/Brass.Weather.2009.720p.WEB.mkv'
    hits = [dict(title='Brass Weather', year=2009, providerId='900101', overview='A storm.'),
            dict(title='Brass Weather: The Long Unabridged Director’s Cut', year=2011, providerId='900102')]
    previews, confirms, added, visits = [], [], [], []
    fail = [True]

    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        params = {key: value[0] for key, value in parse_qs(url.query).items()}
        body = route.request.post_data_json if route.request.method == 'POST' else None
        if path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['movies', 'tv', 'music', 'books'])
        elif path == 'imports/roots':
            data = [root, music]
        elif path == 'imports/candidates':
            file = path_on_disk if params['kind'] == 'movie' else 'The Low Tides/Night Ferry (2001)/02 Lanterns.flac'
            data = dict(files=[dict(path=file, matches=[])], registered=0, skipped=0, truncated=False)
        elif path == 'files/browse-completed':
            data = dict(entries=[], importing=[], truncated=False, skipped=0)
        elif path.endswith('/scan-status'):
            data = dict(status='idle', isScanning=False)
        elif path == 'imports/sources':
            data = []
        elif path == 'imports/targets':
            data = [dict(id='old', label='Paper Tides · 2015', root='/media/films')] if params.get('q') == 'Paper Tides' else []
        elif path == 'discovery/search':
            data = ([dict(title='Night Ferry', year=2001, providerId='album', creator='The Low Tides', creatorId='artist')]
                    if params['kind'] == 'albums' else
                    [dict(title='Paper Tides', year=2015, providerId='1')] if params['q'] == 'Paper Tides' else hits)
        elif path == 'me/library/status':
            data = dict(defaults=None, items={'1': dict(status='requested', libraryId='old', downloadId=None,
                                                        files=0, total=1)} if params['ids'] == '1' else {})
        elif path == 'imports/new-title/preview':
            previews.append(body)
            tracks = [dict(disc=1, number=1, title='Harbor'), dict(disc=1, number=2, title='Lanterns')]
            album = body['kind'] == 'track'
            data = dict(token='t' + str(len(previews)), title=None if album else 'Brass Weather · 2009',
                        destination='/media/' + body['source'], bytes=1048576, tracks=tracks if album else [])
        elif path == 'imports/new-title/confirm':
            confirms.append(body)
            if fail[0]:
                fail[0] = False
                return route.fulfill(status=409, json=dict(error='Preview expired or files changed.'))
            data = dict(id='new', title='Brass Weather · 2009' if len(confirms) < 3 else 'The Low Tides · Night Ferry · 2 · Lanterns', fileId='file')
        elif path == 'discovery':
            added.append(body)
            data = dict(id='wrong')
        else:
            return route.fallback()
        route.fulfill(json=data)

    def fits():
        assert page.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1'), page.viewport_size
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), page.viewport_size

    def scan(folder):
        # Going to the same address again would keep the finished form open.
        visits.append(folder)
        page.goto('http://127.0.0.1:43337/?qa=new-title-' + str(len(visits)) + '#/tools/imports/library')
        page.get_by_label('Registered folder').select_option(folder)
        page.get_by_role('button', name='Scan folder').click()
        page.get_by_text('Match manually to add a title you do not have yet.').wait_for()
        page.get_by_role('button', name='Match manually').click()

    page.route('**/api/v1/**', mock)
    try:
        for width, scheme in ((320, 'dark'), (390, 'light')):
            page.set_viewport_size(dict(width=width, height=844))
            page.emulate_media(color_scheme=scheme)
            scan(root['id'])
            page.get_by_role('button', name='Not in your library yet? Add the movie and link this file').click()
            search = page.get_by_label('Search TMDB')
            assert search.input_value() == 'Brass Weather'
            page.get_by_text('2 matches on TMDB', exact=True).wait_for()
            fits()
        submit = page.get_by_role('button', name='Preview import')
        assert submit.is_disabled()

        # A title that is already here keeps its entry and request. It is picked, not added again.
        search.fill('Paper Tides')
        search.press('Enter')
        page.get_by_role('button', name='Use the library entry for Paper Tides').click()
        page.get_by_label('Destination library entry').locator('option', has_text='Paper Tides').wait_for(state='attached')
        assert not previews
        page.get_by_role('button', name='Not in your library yet?').click()

        hit = page.get_by_role('button', name='Brass Weather, 2009', exact=True)
        hit.focus()
        page.keyboard.press('Space')
        assert hit.get_attribute('aria-pressed') == 'true'
        submit.click()
        note = page.get_by_text('Hamster will not download or upgrade it.')
        note.wait_for()
        fits()
        assert previews == [dict(kind='movie', source=path_on_disk, rootId=root['id'], title='Brass Weather',
                                 year=2009, providerId='900101', overview='A storm.')], previews
        page.get_by_role('button', name='Cancel', exact=True).click()
        note.wait_for(state='detached')
        assert not confirms

        # A failed link says why, keeps the choice and can be tried again.
        submit.click()
        page.get_by_role('button', name='Add and link').click()
        page.get_by_text('Preview expired or files changed.').wait_for()
        assert hit.get_attribute('aria-pressed') == 'true'
        submit.click()
        page.get_by_role('button', name='Add and link').click()
        page.get_by_text('Added Brass Weather · 2009 and linked its file in place. Nothing will be downloaded for this movie.').wait_for()
        assert [c['token'] for c in confirms] == ['t2', 't3'], confirms

        # An album also needs the track that this file holds.
        page.set_viewport_size(dict(width=1280, height=845))
        scan(music['id'])
        page.get_by_role('button', name='Add the album and link this file').click()
        assert page.get_by_label('Search MusicBrainz').input_value() == 'Night Ferry'
        page.get_by_role('button', name='Night Ferry, The Low Tides, 2001').click()
        page.get_by_role('button', name='Preview import').click()
        confirm = page.get_by_role('button', name='Add and link')
        confirm.wait_for()
        assert confirm.is_disabled()
        page.get_by_label('Track in this file').select_option(label='2 · Lanterns')
        fits()
        confirm.click()
        page.get_by_text('Nothing will be downloaded for this album.').wait_for()
        assert confirms[-1] == dict(token='t4', disc=1, number=2), confirms
        assert not added, 'The normal Add must stay out of this'

        # Without a provider match the details can be typed. Episodes and copies have no such path.
        scan(root['id'])
        page.get_by_role('button', name='Add the movie and link this file').click()
        page.get_by_role('button', name='Not listed? Enter the details yourself').click()
        page.get_by_label('Year (optional)').fill('2009')
        page.get_by_role('button', name='Preview import').click()
        confirm.wait_for()
        assert previews[-1] == dict(kind='movie', source=path_on_disk, rootId=root['id'], title='Brass Weather', year=2009), previews[-1]
        page.get_by_label('Media type', exact=True).select_option('episode')
        assert not page.locator('.import-add-title').count()
        page.get_by_role('link', name='Download folder').click()
        page.get_by_role('button', name='Enter a path').click()
        page.get_by_label('Destination library entry').wait_for()
        assert not page.locator('.import-add-title').count()
        page.get_by_role('button', name='Link in place').click()
        page.get_by_role('button', name='Add the movie and link this file').click()
        page.get_by_label('Library folder', exact=True).locator('option', has_text='Films').wait_for(state='attached')
    finally:
        page.unroute('**/api/v1/**', mock)
