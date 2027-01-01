def check_check_incomplete(page):
    """A folder check whose position is gone is incomplete, not disconnected. The page names the entry and offers to
    go on or to start over. Storage that is really away keeps its own steps."""
    entry = 'Shelf/' + 'Relay.' * 14 + '2015.mkv'
    lost = f'The check stopped at “{entry}”, which can no longer be found. The rest of the folder was not checked.'
    unmounted = 'The library folder does not contain the files Hamster has registered in it. Its storage is probably not mounted.'
    error, offline, sent = [lost], [False], []

    def mock(route):
        path, method = route.request.url.split('/api/v1/')[1], route.request.method
        if method == 'POST':
            sent.append(path)
        if path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['movies', 'tv'])
        elif path == 'imports/folders':
            data = dict(id='c2') if method == 'POST' and len(sent) > 1 else dict(id='c1') if method == 'POST' else dict(
                roots=[dict(id='r', name='Old collection', path='/media/old', media='movies')], checks=[], lookup=True)
        elif path in ('imports/folders/c1', 'imports/folders/c2'):
            fresh = path.endswith('c2')
            data = dict(id=path[-2:], root='Old collection', path='/media/old', phase='scanning', registered=0, skipped=0, partial=False,
                        error=None if fresh else error[0], interrupted=not fresh, offline=offline[0], undoneAt=None,
                        progress=dict(files=2000, titles=0, lookedUp=0, queued=0, done=0, added=0, failed=0))
        elif path == 'imports/folders/c1/continue':
            data = dict(id='c1')
        else:
            return route.fallback()
        route.fulfill(json=data)

    page.route('**/api/v1/**', mock)
    try:
        page.goto('http://127.0.0.1:43337/?qa=check-incomplete#/tools/imports/library')
        page.get_by_role('button', name='Add a folder', exact=True).click()
        page.get_by_role('button', name='Check folder').click()
        page.get_by_role('heading', name='Check incomplete: Old collection').wait_for()
        page.get_by_role('alert').get_by_text(lost).wait_for()
        page.get_by_text('2,000 files found').wait_for()
        view = page.locator('.intake')
        for text in ('Is the entry back?', 'Did you rename or delete it?', 'changes nothing in your library'):
            view.get_by_text(text).first.wait_for()
        assert not view.get_by_text('Reconnect the storage of').count()
        for width, scheme in ((320, 'dark'), (390, 'light'), (1280, 'dark')):
            page.set_viewport_size(dict(width=width, height=844))
            page.emulate_media(color_scheme=scheme)
            assert page.evaluate('document.body.scrollWidth <= innerWidth'), width
            assert page.locator('.ws-body').evaluate('el => el.scrollWidth <= el.clientWidth + 1'), width
        # Trying again finds the share itself gone, which has other steps.
        error[0], offline[0] = unmounted, True
        page.get_by_role('button', name='Continue', exact=True).click()
        page.get_by_role('heading', name='Paused: Old collection').wait_for()
        view.get_by_text('Reconnect the storage of').wait_for()
        assert not page.get_by_role('button', name='Check again from the start').count()
        error[0], offline[0] = lost, False
        page.get_by_role('button', name='Continue', exact=True).click()
        page.get_by_role('button', name='Check again from the start').click()
        page.get_by_role('heading', name='Reading the folder: Old collection').wait_for()
        assert sent == ['imports/folders'] + ['imports/folders/c1/continue'] * 2 + ['imports/folders'], sent
    finally:
        page.unroute('**/api/v1/**', mock)
