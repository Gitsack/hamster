ROOT = '00000000-0000-0000-0000-0000000000f1'
LIST = '00000000-0000-0000-0000-0000000000c1'
MOVIES = ['00000000-0000-0000-0000-0000000000%s' % n for n in ('b1', 'b2', 'b3')]

def check_held_movies(page):
    """A list sync adds movies that an undo left in a folder, but does not request them. The result
    says so once, with the way to the file and the way to a download."""
    folders = [dict(id=ROOT, name='Old collection with quite a long name')]
    movie = lambda n, title, state, unsure=False: dict(id=MOVIES[n], title=title, state=state, unsure=unsure, folders=folders)
    held = [[movie(0, 'Brass Weather', 'present'), movie(1, 'Copperline', 'changed', True), movie(2, 'Harbor Lights', 'unknown')],
            [], [movie(0, 'Brass Weather', 'present')], None]
    syncs = []
    row = dict(id=LIST, name='Films to see', type='simkl_watchlist', mediaType='movies', settings={}, enabled=True, autoAdd=True)
    def mock(route):
        path, method = route.request.url.split('/api/v1/')[1].split('?')[0], route.request.method
        if path == 'import-lists/' + LIST + '/sync':
            syncs.append(route.request.post_data_json)
            now = held[len(syncs) - 1]
            reply = dict(listId=LIST, listName=row['name'], itemsFound=5, itemsAdded=5, itemsExisting=0, preview=False, errors=[], sample=['Brass Weather'])
            if now is not None: reply['held'] = now
            return route.fulfill(json=reply)
        reply = {'capabilities': dict(writable=True, jobs=True, media=['movies', 'tv']), 'import-lists': [row],
                 'imports/folders': dict(roots=[dict(id=ROOT, name=folders[0]['name'], path='/media/old', media=None)], checks=[], lookup=True),
                 }.get(path)
        return route.fulfill(json=reply) if reply is not None and method == 'GET' else route.fallback()
    def sync():
        page.get_by_role('button', name='Sync list', exact=True).click()
        page.locator('.il-result').get_by_text('5 matching').wait_for()
    def accept(dialog): dialog.accept()
    note = page.get_by_role('region', name='Added without requesting a download')
    page.on('dialog', accept)
    page.route('**/api/v1/**', mock)
    try:
        page.goto('http://127.0.0.1:43337/?qa=held#/tools/lists')
        sync()
        note.get_by_role('heading', name='3 movies were added, but not requested').wait_for()
        for text in ('Hamster just found the file', 'it changed since the undo', 'the storage may be disconnected',
                     'it could be another film', 'Request for library', 'reconnect it and check the folder first'):
            note.get_by_text(text).first.wait_for()
        assert note.get_by_role('link').evaluate_all('links => links.map(a => a.hash)') == ['#/movies/' + id for id in MOVIES]
        for width, scheme in ((320, 'dark'), (390, 'light'), (1280, 'dark')):
            page.set_viewport_size(dict(width=width, height=844))
            page.emulate_media(color_scheme=scheme)
            assert page.evaluate('document.documentElement.scrollWidth <= innerWidth'), width
            assert note.evaluate('el => el.scrollWidth <= el.clientWidth + 1'), width
        # Said once: the next sync has nothing new. A server without the field works as well.
        sync()
        note.wait_for(state='detached')
        sync()
        note.get_by_role('heading', name='1 movie was added, but not requested').wait_for()
        assert not note.get_by_text('reconnect it').count()
        note.get_by_role('button', name='Check Old collection').click()
        page.get_by_role('button', name='Check folder', exact=True).wait_for()
        assert page.get_by_label('Library folder').input_value() == ROOT
        page.goto('http://127.0.0.1:43337/?qa=held2#/tools/lists')
        sync()
        assert len(syncs) == 4 and not note.count()
    finally:
        page.unroute('**/api/v1/**', mock)
        page.remove_listener('dialog', accept)
