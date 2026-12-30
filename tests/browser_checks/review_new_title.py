EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/imports/new-title/confirm', 409)] * 2

def check_review_new_title(page):
    """Add and link from the Review page: the right file, cancel, a failure, retry and the row afterwards."""
    from urllib.parse import parse_qs, urlsplit

    root = '00000000-0000-0000-0000-0000000000f1'
    # Two files share a name, so only the folder tells them apart.
    paths = ['Brass Weather (2009)/movie.mkv', 'Brass Weather (2016)/movie.mkv']
    waiting, matched, fail = [], [], [True]
    previews, confirms, updates = [], [], []

    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        params = {key: value[0] for key, value in parse_qs(url.query).items()}
        if path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['movies'])
        elif path == 'unmatched/stats':
            data = dict(pending=len(waiting), ignored=0, matched=len(matched))
        elif path == 'unmatched':
            data = [dict(id=p, fileName='movie.mkv', relativePath=p, rootFolderId=root, mediaType='movies', size='1048576')
                    for p in {'pending': waiting, 'matched': matched}.get(params['status'], [])]
        elif path.startswith('unmatched/'):
            updates.append(path)
            data = dict(updated=1)
        elif path == 'imports/targets':
            data = []
        elif path == 'discovery/search':
            data = [dict(title='Brass Weather', year=2009, providerId='900101'),
                    dict(title='Brass Weather', year=2016, providerId='900105')]
        elif path == 'me/library/status':
            data = dict(defaults=None, items={})
        elif path == 'imports/new-title/preview':
            previews.append(route.request.post_data_json)
            data = dict(token='t' + str(len(previews)), title='Brass Weather · 2016', destination='/media/' + paths[1],
                        bytes=1048576, tracks=[])
        elif path == 'imports/new-title/confirm':
            confirms.append(route.request.post_data_json['token'])
            if fail[0]:
                fail[0] = False
                return route.fulfill(status=409, json=dict(error='Preview expired or files changed.'))
            # The server moves the record together with the link.
            waiting.remove(paths[1])
            matched.append(paths[1])
            data = dict(id='new', title='Brass Weather · 2016', fileId='file')
        else:
            return route.fallback()
        route.fulfill(json=data)

    def fits():
        assert page.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1'), page.viewport_size

    def tab(name, count):
        page.get_by_role('group', name='Review status').get_by_role('button', name=name + ' ' + str(count), exact=True).wait_for()

    page.route('**/api/v1/**', mock)
    try:
        for width, scheme in ((390, 'dark'), (1280, 'light')):
            waiting[:], matched[:], fail[0] = paths, [], True
            for seen in (previews, confirms, updates):
                seen.clear()
            page.set_viewport_size(dict(width=width, height=844))
            page.emulate_media(color_scheme=scheme)
            page.goto(f'http://127.0.0.1:43337/?qa=review-title-{width}#/tools/review')
            rows = [page.locator('.import-row').filter(has=page.locator('code', has_text=p)) for p in paths]
            tab('Pending', 2)
            for row in rows:
                row.get_by_role('button', name='Match', exact=True).click()
            assert page.locator('form.import-file').count() == 1
            form = rows[1].locator('form.import-file')
            form.get_by_role('button', name='Add the movie and link this file').click()
            form.get_by_role('button', name='Brass Weather, 2016', exact=True).click()
            preview = form.get_by_role('button', name='Preview import')
            confirm = form.get_by_role('button', name='Add and link')
            preview.click()
            confirm.wait_for()
            fits()
            assert (previews[0]['source'], previews[0]['rootId'], previews[0]['providerId']) == (paths[1], root, '900105'), previews

            form.get_by_role('button', name='Cancel', exact=True).click()
            preview.wait_for()
            tab('Pending', 2)
            assert not confirms

            preview.click()
            confirm.click()
            form.get_by_text('Preview expired or files changed.').wait_for()
            tab('Pending', 2)
            preview.click()
            confirm.click()

            rows[1].wait_for(state='detached')
            page.get_by_text('Added Brass Weather · 2016 and linked its file in place.').wait_for()
            tab('Pending', 1)
            tab('Matched', 1)
            assert rows[0].count() == 1 and not page.locator('form.import-file').count()
            assert confirms == ['t2', 't3'], confirms
            assert not updates, 'The link already moved the record: ' + str(updates)
            fits()
            page.get_by_role('button', name='Matched 1', exact=True).click()
            rows[1].wait_for()
            assert not page.get_by_text('Added Brass Weather').count()
    finally:
        page.unroute('**/api/v1/**', mock)
