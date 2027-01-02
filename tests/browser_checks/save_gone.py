from urllib.parse import urlsplit

ID = '00000000-0000-0000-0000-0000000000d1'
EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/me/library/movies/' + ID, 404)] * 2

def check_save_gone(page):
    """The title leaves the library while someone saves it or cancels a request. Both still
    count, so the page says that instead of an error. A proxy's own 404 proves nothing."""
    film = dict(id=ID, title='Silver River', year=2022, genres=[], hasFile=True, requested=False,
                monitored=False, releaseDate='2022-03-02', status='released')
    state = dict(mediaType='movie', externalId='409', saved=False, requested=False)
    writes, gone = [], [None]
    def mock(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=False, media=['movies']))
        if path == 'movies':
            return route.fulfill(json=[film])
        if path == 'movies/' + ID:
            return route.fulfill(json=film)
        if path == 'me/library/movies/' + ID:
            if not gone[0]: return route.fulfill(json=state)
            return route.fulfill(status=404, **gone[0])
        if path in ('watchlist/movie/409', 'me/requests/movie/409'):
            writes.append(route.request.method + ' ' + path)
            gone[0] = answer
            return route.fulfill(status=204)
        return route.fallback()
    message = 'This title is no longer in the library.'
    own = dict(json=dict(error=message))
    cases = (
        ('Save to watchlist', False, own, 'Saved to your watchlist. ' + message),
        ('Cancel request and save', True, own, 'Your request is cancelled and the title is saved. ' + message),
    )
    page.route('**/api/v1/**', mock)
    try:
        for n, (button, requested, answer, text) in enumerate(cases):
            gone[0] = None
            state['requested'] = requested
            page.goto(f'http://127.0.0.1:43337/?qa=gone{n}#/movies/{ID}')
            for width, scheme in ((1280, 'light'), (320, 'dark')):
                page.set_viewport_size(dict(width=width, height=844))
                page.emulate_media(color_scheme=scheme)
            page.get_by_role('button', name='More actions').click()
            page.get_by_role('button', name=button, exact=True).click()
            note = page.get_by_role('status').filter(has_text=text)
            note.wait_for()
            box = note.bounding_box()
            assert box['x'] >= 0 and box['x'] + box['width'] <= 320, box
            assert not page.get_by_text('Watchlist unavailable').count()
        assert writes == ['PUT watchlist/movie/409', 'DELETE me/requests/movie/409'], writes
    finally:
        page.unroute('**/api/v1/**', mock)
