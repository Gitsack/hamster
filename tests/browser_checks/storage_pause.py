def check_storage_pause(page):
    """System → Health explains why imports into one folder wait and how to continue safely."""
    original = page.viewport_size
    folders = [dict(name='Books', path='/media/books', status='ok', problem=None),
               dict(name='Movies', path='/media/movies', status='error', problem='unmounted'),
               dict(name='Music', path='/media/music', status='error', problem='stalled')]
    report = dict(level='error', checkedAt='2026-12-30T10:00:00Z', rootFolders=folders,
                  checks=[dict(name='database', status='ok', latencyMs=2), dict(name='rootFolders', status='error')])
    page.route('**/api/v1/system/health*', lambda route: route.fulfill(json=report))
    try:
        for width in (320, 390, 1280):
            for scheme in ('light', 'dark'):
                page.emulate_media(color_scheme=scheme)
                page.set_viewport_size(dict(width=width, height=900))
                page.goto(f'http://127.0.0.1:43337/?qa=pause-{width}-{scheme}#/tools/system')
                row = page.locator('.sys-row', has=page.get_by_text('Movies', exact=True))
                row.get_by_text('Not mounted', exact=True).wait_for()
                text = row.inner_text()
                for part in ('Imports into this folder are paused', 'Storage disconnected?',
                             'on purpose?', 'hamster-library.txt'):
                    assert part in text, (part, text)
                # Only the affected folder carries the explanation.
                assert page.get_by_text('hamster-library.txt').count() == 1
                assert page.get_by_text('Other folders are not affected.').count() == 1
                assert page.evaluate('document.documentElement.scrollWidth <= innerWidth'), width
    finally:
        page.unroute('**/api/v1/system/health*')
        page.emulate_media(color_scheme='light')
        page.set_viewport_size(original)
