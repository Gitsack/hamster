LIST = '00000000-0000-0000-0000-0000000000c2'
NAMES = [dict(title='Papierkomet', year=2018), dict(title='An invented film with quite a long title that has to wrap', year=None)]

def check_deferred_movies(page):
    """A sync that could not ask TMDB names the movies it left, says why and how to go on. The
    next sync has them."""
    replies = [dict(itemsAdded=3, deferred=NAMES, deferredReason='TMDB did not respond.'),
               dict(itemsAdded=0, deferred=NAMES[:1], deferredReason='TMDB rejected the API key.'),
               dict(itemsAdded=1, deferred=[], deferredReason=None)]
    syncs = []
    row = dict(id=LIST, name='Films from IMDb', type='imdb_list', mediaType='movies', settings=dict(imdbListId='ls1234'), enabled=True, autoAdd=True)
    def mock(route):
        path, method = route.request.url.split('/api/v1/')[1].split('?')[0], route.request.method
        if path == 'import-lists/' + LIST + '/sync':
            syncs.append(route.request.post_data_json)
            return route.fulfill(json=dict(dict(listId=LIST, listName=row['name'], itemsFound=5, itemsExisting=0, preview=False,
                                                errors=[], sample=[], held=[]), **replies[len(syncs) - 1]))
        reply = {'capabilities': dict(writable=True, jobs=True, media=['movies', 'tv']), 'import-lists': [row]}.get(path)
        return route.fulfill(json=reply) if reply is not None and method == 'GET' else route.fallback()
    def sync(): page.get_by_role('button', name='Sync list', exact=True).click()
    def accept(dialog): dialog.accept()
    note = page.get_by_role('region', name='Left for the next sync')
    page.on('dialog', accept)
    page.route('**/api/v1/**', mock)
    try:
        page.goto('http://127.0.0.1:43337/?qa=deferred#/tools/lists')
        page.locator('input[type=file]').set_input_files(dict(name='list.csv', mimeType='text/csv', buffer=b'Const,Title'))
        sync()
        note.get_by_role('heading', name='2 movies were left for the next sync').wait_for()
        page.get_by_text('3 added · 0 already in library · 2 left for later').wait_for()
        for text in ('Papierkomet (2018)', 'has to wrap', 'TMDB did not respond.', 'Nothing was added, requested or downloaded',
                     'again once TMDB can be reached', 'choose the CSV file again'):
            note.get_by_text(text).first.wait_for()
        for width, scheme in ((320, 'dark'), (390, 'light'), (1280, 'dark')):
            page.set_viewport_size(dict(width=width, height=844))
            page.emulate_media(color_scheme=scheme)
            assert page.evaluate('document.documentElement.scrollWidth <= innerWidth'), width
            assert note.evaluate('el => el.scrollWidth <= el.clientWidth + 1'), width
        # Still away, then back. The chosen file is sent every time.
        sync()
        note.get_by_role('heading', name='1 movie was left for the next sync').wait_for()
        note.get_by_text('TMDB rejected the API key.').wait_for()
        assert note.get_by_role('link').evaluate_all('links => links.map(a => a.hash)') == ['#/tools/media']
        sync()
        page.get_by_text('1 added · 0 already in library').wait_for()
        assert not note.count() and not page.get_by_text('left for later').count()
        assert [body['csv'] for body in syncs] == ['Const,Title'] * 3
        page.goto('http://127.0.0.1:43337/?qa=deferred2#/tools/media')
        page.get_by_role('navigation', name='Media settings').get_by_role('link', name='Libraries', exact=True).wait_for()
    finally:
        page.unroute('**/api/v1/**', mock)
        page.remove_listener('dialog', accept)
