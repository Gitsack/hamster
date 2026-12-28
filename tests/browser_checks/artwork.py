def png(width, height):
    import struct, zlib
    def chunk(kind, data):
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))
    rows = b''.join(b'\0' + b'\x80\x60\x40' * width for _ in range(height))
    return (b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 2, 0, 0, 0))
            + chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b''))

# Same shape as the server's placeholder: one intrinsic pixel, so tiles show their icon.
ARTWORK_PLACEHOLDER = ('<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1" '
                       'viewBox="0 0 1 1" preserveAspectRatio="none"><rect width="1" height="1" fill="#8884"/></svg>')

def check_artwork(page):
    """Library artwork loads only from Hamster, lazily, with reserved space, and never breaks."""
    from urllib.parse import parse_qs, urlsplit

    remote = {
        'movies': [f'https://image.tmdb.org/t/p/original/poster{n}.jpg' for n in range(4)],
        'albums': [f'https://coverartarchive.org/release-group/{n}/front' for n in range(4)],
    }
    asked, third_party = [], []
    mode = {'placeholder': False}
    def rows(section):
        def handler(route):
            row = route.fetch().json()[0]
            route.fulfill(json=[dict(row, id=row['id'] if n == 0 else f'00000000-0000-0000-0000-00000000a{n:03}',
                                     title=f'Artwork {n}', posterUrl=url, coverUrl=url)
                                for n, url in enumerate(remote[section])])
        return handler
    def artwork(route):
        query = parse_qs(urlsplit(route.request.url).query)
        asked.append((query['url'][0], query['size'][0]))
        if mode['placeholder']:
            route.fulfill(status=200, content_type='image/svg+xml', body=ARTWORK_PLACEHOLDER,
                          headers={'X-Artwork': 'placeholder', 'Cache-Control': 'no-store'})
        else:
            route.fulfill(status=200, content_type='image/png', body=png(12, 18),
                          headers={'Cache-Control': 'no-store'})
    def outside(route):
        third_party.append(route.request.url)
        route.abort()
    hosts = ('https://image.tmdb.org/**', 'https://coverartarchive.org/**',
             'https://covers.openlibrary.org/**', 'https://archive.org/**')
    for host in hosts:
        page.route(host, outside)
    page.route('**/api/v1/artwork?*', artwork)
    movies, albums = rows('movies'), rows('albums')
    page.route('**/api/v1/movies', movies)
    page.route('**/api/v1/albums', albums)
    original, start = page.viewport_size, page.url
    try:
        page.set_viewport_size(dict(width=1280, height=1600))
        for placeholder in (False, True):
            mode['placeholder'] = placeholder
            for section in ('movies', 'albums'):
                asked.clear()
                page.goto(f'http://127.0.0.1:43337/?qa=artwork-{int(placeholder)}#/{section}')
                page.locator('.movie .poster').nth(len(remote[section]) - 1).wait_for()
                # Settled: every tile shows either a finished image or its fallback icon.
                page.wait_for_function("""n => {
                    const tiles = [...document.querySelectorAll('.movie .poster')]
                    return tiles.length >= n && tiles.every(t => {
                        const img = t.querySelector('img')
                        return img ? img.complete : !!t.querySelector('svg')})}""",
                    arg=len(remote[section]))
                assert not third_party, third_party
                if placeholder:
                    # Upstream had nothing: every tile falls back to its media icon, none is blank.
                    assert page.locator('.movie .poster').evaluate_all("""tiles => tiles.every(t =>
                        !t.querySelector('img') && !!t.querySelector('svg'))"""), section
                    assert sorted(asked) == sorted((u, 'thumb') for u in remote[section]), asked
                    continue
                imgs = page.locator('.movie .poster img').evaluate_all("""imgs => imgs.map(i => ({
                    src: i.currentSrc || i.src, loading: i.getAttribute('loading'),
                    width: i.getAttribute('width'), height: i.getAttribute('height'),
                    natural: i.naturalWidth}))""")
                assert len(imgs) == len(remote[section]), (section, placeholder, imgs)
                for img in imgs:
                    url = urlsplit(img['src'])
                    assert url.netloc == '127.0.0.1:43337' and url.path == '/api/v1/artwork', img
                    assert img['loading'] == 'lazy' and img['width'] and img['height'], img
                    assert img['natural'] > 0, img
                # Square covers for music and 2:3 posters for films, so nothing shifts on load.
                ratio = {round(int(i['width']) / int(i['height']), 2) for i in imgs}
                assert ratio == ({1.0} if section == 'albums' else {0.67}), (section, imgs)
                assert sorted(asked) == sorted((u, 'thumb') for u in remote[section]), asked
                # A failed upstream still shows a tile, never a broken image.
                assert page.locator('.movie .poster').evaluate_all("""tiles => tiles.every(t => {
                    const img = t.querySelector('img')
                    return img ? img.complete && img.naturalWidth > 0 : !!t.querySelector('svg')})""")
        assert not third_party, third_party
    finally:
        page.unroute('**/api/v1/artwork?*', artwork)
        page.unroute('**/api/v1/movies', movies)
        page.unroute('**/api/v1/albums', albums)
        for host in hosts:
            page.unroute(host, outside)
        page.set_viewport_size(original)
        page.goto(start)
        page.locator('.movie').first.wait_for()
