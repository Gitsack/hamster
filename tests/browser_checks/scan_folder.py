EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/imports/confirm', 409)] * 3

def check_scan_folder(page):
    """Continue a long folder scan, keep the place while matching by hand, and link a late file."""
    from urllib.parse import parse_qs, urlsplit

    root = dict(id='00000000-0000-0000-0000-0000000000f1', name='Long shelf', media='movies')
    names = [f'Shelf {i // 50:02}/A rather long invented folder name (2001)/Invented {i:04}.mkv' for i in range(250)]
    asked, confirms, fail = [], [], []

    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        params = {key: value[0] for key, value in parse_qs(url.query).items()}
        if path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['movies', 'tv', 'music', 'books'])
        elif path == 'imports/roots':
            data = [root]
        elif path.endswith('/scan-status'):
            data = dict(status='idle', isScanning=False)
        elif path == 'imports/candidates':
            after = params.get('after')
            asked.append(after)
            if fail and fail.pop():
                return route.abort()
            start = names.index(after) + 1 if after else 0
            part = names[start:start + 100]
            data = dict(files=[dict(path=p, matches=[dict(id='m', label='Invented 0249 · 2001')] if p == names[-1] else [])
                               for p in part],
                        registered=7, skipped=0, tooDeep=start == 200, targetsLimited=False, truncated=True,
                        next=part[-1] if start + 100 < len(names) else None)
        elif path == 'imports/targets':
            data = [dict(id='t', label='Hand picked · 2001', root='/media/shelf')]
        elif path == 'imports/preview':
            data = dict(token='t', title='Invented · 2001', bytes=1024,
                        destination='/media/shelf/' + route.request.post_data_json['source'])
        elif path == 'imports/confirm':
            confirms.append(1)
            if len(confirms) == 2:
                return route.fulfill(status=409, json=dict(error='Preview expired or files changed.'))
            data = dict(fileId='f')
        else:
            return route.fallback()
        route.fulfill(json=data)

    def fits():
        assert page.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1'), page.viewport_size
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), page.viewport_size

    rows = page.locator('.import-row')
    more = page.get_by_role('button', name='Continue scanning')
    page.route('**/api/v1/**', mock)
    for width, scheme in ((1280, 'light'), (390, 'dark'), (320, 'light')):
        asked.clear(); confirms.clear(); fail.clear()
        page.set_viewport_size(dict(width=width, height=844))
        page.emulate_media(color_scheme=scheme)
        page.goto('http://127.0.0.1:43337/?qa=scan-' + str(width) + '#/tools/imports/library')
        page.get_by_label('Registered folder').select_option(root['id'])
        page.get_by_role('button', name='Scan folder').click()
        page.get_by_text('More of this folder is left to scan.').wait_for()
        assert rows.count() == 100
        fits()

        # A failed step keeps the files and the place, and says so beside the button.
        fail.append(True)
        more.click()
        page.locator('.import-more [role=alert]').wait_for()
        assert rows.count() == 100
        assert page.get_by_text('Page 1 of', exact=False).count() == 0
        more.click()
        page.get_by_text('Page 2 of 2', exact=True).wait_for()
        assert page.locator('.import-row code').first.inner_text() == names[100]
        assert rows.count() == 100

        # Matching by hand returns to the same page without the linked file.
        page.get_by_role('button', name='Match manually').nth(50).click()
        page.get_by_label('Destination library entry').select_option('t')
        page.get_by_role('button', name='Preview import').click()
        page.get_by_role('button', name='Confirm link').click()
        page.get_by_text('Linked Invented · 2001 in place.').wait_for()
        fits()
        page.get_by_role('button', name='Back to scan results').click()
        page.get_by_text('Page 2 of 2', exact=True).wait_for()
        assert rows.count() == 99
        assert not page.get_by_text(names[150], exact=True).count()

        more.click()
        page.get_by_text('End of folder.').wait_for()
        page.get_by_text('Folders nested more than 12 levels deep are not scanned.').wait_for()
        assert not more.count()
        assert asked == [None, names[99], names[99], names[199]], asked
        shown = []
        while page.get_by_role('button', name='Previous').is_enabled():
            page.get_by_role('button', name='Previous').click()
        for number in (1, 2, 3):
            page.get_by_text(f'Page {number} of 3', exact=True).wait_for()
            shown += page.locator('.import-row code').all_inner_texts()
            if number < 3:
                page.get_by_role('button', name='Next', exact=True).click()
        assert shown == [name for name in names if name != names[150]]

        # A late file: the error of a failed link stays beside it, and a retry links it.
        late = rows.last
        for attempt in range(2):
            late.get_by_role('button', name='Review').click()
            fits()
            late.get_by_role('button', name='Confirm link').click()
            if not attempt:
                late.get_by_role('alert').wait_for()
        page.get_by_text('Linked Invented · 2001. Scan again').wait_for()
        assert rows.count() == 48
        assert page.locator('.import-summary').inner_text().split()[:4] == ['248', 'unregistered', '23', 'registered']
        fits()
    page.unroute('**/api/v1/**')
