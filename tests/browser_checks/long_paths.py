EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/imports/confirm', 409)]

def check_long_paths(page):
    """Paths beyond 255 characters stay complete and inside the page, and a refused link can be retried."""
    root = dict(id='00000000-0000-0000-0000-0000000000d1', name='Films', media='movies')
    folder = 'Invented_Shelf_Without_Spaces' * 6 + '/' + '架空の映画棚' * 11 + '/' + 'Größe ' * 20 + 'x/'
    paths = [folder + 'Delta 1.mp4', folder + 'Delta 2.mp4']
    problem = ('This path is too long for the current database. Nothing was linked or copied. Back up the database, '
               'restart Hamster with HAMSTER_MIGRATE=true and try again, or shorten the folder names.')
    asked, fail = [], [True]

    def mock(route):
        path = route.request.url.split('/api/v1/')[1].split('?')[0]
        if path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['movies', 'tv', 'music', 'books'])
        elif path == 'imports/roots':
            data = [root]
        elif path == 'imports/candidates':
            data = dict(files=[dict(path=p, matches=[dict(id=p[-5], label='Delta ' + p[-5])]) for p in paths],
                        registered=0, skipped=0, truncated=False)
        elif path.endswith('/scan-status'):
            data = dict(status='idle', isScanning=False)
        elif path == 'imports/preview':
            asked.append(route.request.post_data_json['source'])
            data = dict(token='t', title='Delta 2', destination='/media/' + asked[-1], bytes=1048576)
        elif path == 'imports/confirm':
            if fail[0]:
                fail[0] = False
                return route.fulfill(status=409, json=dict(error=problem))
            data = dict(fileId='file')
        else:
            return route.fallback()
        route.fulfill(json=data)

    def fits():
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), page.viewport_size
        assert page.locator('.import-board').evaluate('''board => [board, ...board.querySelectorAll('*')].every(el =>
            el.getBoundingClientRect().right <= innerWidth + 1)'''), page.viewport_size

    page.route('**/api/v1/**', mock)
    for width, scheme in ((320, 'dark'), (390, 'light'), (1280, 'dark')):
        fail[0] = width == 390
        page.set_viewport_size(dict(width=width, height=844))
        page.emulate_media(color_scheme=scheme)
        page.goto('http://127.0.0.1:43337/?qa=long-paths-' + str(width) + '#/tools/imports/library')
        page.get_by_label('Registered folder').select_option(root['id'])
        page.get_by_role('button', name='Scan folder').click()
        row = page.locator('.import-row').filter(has_text='Delta 2')
        row.wait_for()
        assert page.locator('.import-row code').all_text_contents() == paths
        fits()
        review = row.get_by_role('button', name='Review')
        review.click()
        confirm = row.get_by_role('button', name='Confirm link')
        confirm.wait_for()
        assert row.locator('.import-plan code').text_content() == '/media/' + paths[1]
        fits()
        if width == 390:
            confirm.click()
            page.get_by_role('alert').filter(has_text='HAMSTER_MIGRATE=true').wait_for()
            fits()
            review.click()
        confirm.click()
        page.get_by_text('Linked Delta 2').wait_for()
        row.wait_for(state='detached')
        assert page.locator('.import-row').count() == 1
        assert asked[-1] == paths[1]
    page.unroute('**/api/v1/**', mock)
