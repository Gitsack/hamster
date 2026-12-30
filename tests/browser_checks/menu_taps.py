"""On touch screens, a tap outside an open menu closes it and does nothing else."""
import re
from urllib.parse import urlsplit

ROOT = 'http://127.0.0.1:43337/'
SHOW = '00000000-0000-0000-0000-000000000002'
IDS = [f'00000000-0000-0000-0000-00000000d{n:03}' for n in range(4)]
OPEN = ':popover-open'


def mock_library(page, writes):
    """Four titles with different settings and one show. No change reaches the server."""
    def episode(n, on_disk, requested):
        return dict(id=f'e{n}', episodeNumber=n, title=f'Part {n}', requested=requested, hasFile=on_disk,
                    episodeFileId=f'f{n}' if on_disk else None, airDate='2020-01-01')
    show = dict(id=SHOW, title='Harbor Lights', year=2026, episodeCount=3, downloadedEpisodeCount=1,
                requested=True, monitored=True, seasons=[dict(seasonNumber=1, episodes=[
                    episode(1, True, False), episode(2, False, True), episode(3, False, False)])])

    def mock(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path.endswith('/download'):
            return route.fulfill(body='file', headers={'Content-Disposition': 'attachment; filename="part.mkv"'})
        if route.request.method not in ('GET', 'HEAD'):
            writes.append((path, route.request.post_data_json))
            return route.fulfill(json=dict(processed=len(IDS), errors=[]))
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=False, media=['movies', 'tv', 'music', 'books']))
        if path in ('movies', 'albums'):
            row = route.fetch().json()[0]
            return route.fulfill(json=[dict(row, id=key, title=f'Title {n}', hasFile=False, requested=n % 2 == 0,
                                            monitored=n % 2 == 1) for n, key in enumerate(IDS)])
        if path == 'tvshows':
            return route.fulfill(json=[show])
        if path == 'tvshows/' + SHOW:
            return route.fulfill(json=show)
        if path == 'qualityprofiles':
            return route.fulfill(json=[dict(id='p1', name='HD', mediaType='movies')])
        if path == 'tags':
            return route.fulfill(json=[dict(id='t1', name='Family', mediaCount=0)])
        return route.fallback()

    page.route('**/api/v1/**', mock)


def tap(page, locator):
    """A finger, unlike locator.tap(), does not wait for the control to be uncovered."""
    box = locator.bounding_box()
    page.touchscreen.tap(box['x'] + box['width'] / 2, box['y'] + box['height'] / 2)
    page.wait_for_timeout(150)


def check_menu_taps(page):
    context = page.context.browser.new_context(storage_state=page.context.storage_state(), is_mobile=True,
                                               has_touch=True, viewport=dict(width=390, height=844))
    try:
        touch_checks(context)
    finally:
        context.close()
    mouse_checks(page)


def touch_checks(context):
    page = context.new_page()
    page.set_default_timeout(12000)
    writes, files = [], []
    page.on('download', lambda d: files.append(urlsplit(d.url).path))
    mock_library(page, writes)
    menu = page.locator(OPEN)
    bar = page.get_by_role('group', name='Bulk actions')
    action = lambda name: bar.get_by_role('button', name=name, exact=True)
    state = lambda: (page.url, page.locator('dialog[open]').count(), len(writes), len(files))

    def only_closes(opener, control):
        """Open the menu, tap the control: closed, and nothing else happened."""
        opener.tap()
        menu.wait_for()
        page.wait_for_load_state('networkidle')
        before = state()
        tap(page, control)
        assert not menu.count(), 'The menu closes'
        assert state() == before, (before, state(), writes, files)

    def select(section):
        page.goto(f'{ROOT}?qa=taps-{section}#/{section}')
        page.get_by_role('button', name='Select', exact=True).click()
        page.get_by_role('button', name=re.compile('^Select all')).click()
        bar.get_by_text('4 selected').wait_for()

    # A mixed selection keeps its settings until the second, intended tap.
    select('movies')
    for opener, name, sent in (('Tags', 'Follow', 'monitor'), ('Quality profile', 'Unfollow', 'unmonitor')):
        writes.clear()
        only_closes(action(opener), action(name))
        bar.get_by_text('4 selected').wait_for()
        tap(page, action(name))
        assert [(path, body['action'], sorted(body['ids'])) for path, body in writes] == [
            ('movies/bulk', sent, IDS)], writes
        page.wait_for_load_state('networkidle')
    # Cards, links and the other menu wait for a second tap too.
    only_closes(action('Tags'), page.locator('.movie').first)
    bar.get_by_text('4 selected').wait_for()
    only_closes(action('Tags'), page.get_by_role('link', name='TV shows').first)
    only_closes(action('Tags'), action('Quality profile'))
    tap(page, action('Quality profile'))
    # The rows of the menu work with one tap.
    writes.clear()
    tap(page, menu.get_by_role('button', name='HD', exact=True))
    assert [body['qualityProfileId'] for _, body in writes] == ['p1'], writes
    page.wait_for_load_state('networkidle')
    # Its own button closes it, and a key right after an outside tap still counts.
    tap(page, action('Tags'))
    menu.wait_for()
    tap(page, action('Tags'))
    assert not menu.count()
    writes.clear()
    only_closes(action('Tags'), action('Follow'))
    assert page.evaluate('document.activeElement.innerText') == 'Tags'
    page.keyboard.press('Enter')
    menu.wait_for()
    page.keyboard.press('Escape')
    assert not menu.count() and not writes

    select('albums')
    for name, sent in (('Request', 'request'), ('Clear request', 'unrequest')):
        writes.clear()
        only_closes(action('Tags'), action(name))
        tap(page, action(name))
        assert [body['action'] for _, body in writes] == [sent], writes
        page.wait_for_load_state('networkidle')

    # More actions of a show: requests, watched and files saved to the phone.
    page.goto(f'{ROOT}?qa=taps-show#/tvshows/{SHOW}')
    more = page.get_by_role('button', name='More actions')
    more.wait_for()
    entry = lambda name: page.locator('.entry').get_by_role('button', name=name, exact=True)
    entry('Request S01E03').wait_for()
    for control, path in ((entry('Unrequest S01E02'), f'tvshows/{SHOW}/episodes/e2/request'),
                          (entry('Request S01E03'), f'tvshows/{SHOW}/episodes/e3/request'),
                          (entry('Mark S01E01 watched'), 'user/watched')):
        writes.clear()
        only_closes(more, control)
        tap(page, control)
        assert [sent for sent, _ in writes] == [path], writes
        page.wait_for_load_state('networkidle')
    download = page.locator('.entry').get_by_role('link', name=re.compile('^Download'))
    only_closes(more, download)
    with page.expect_download():
        tap(page, download)
    assert files == ['/api/v1/files/episodes/f1/download'], files
    # The tag list stays shut, and Close needs its own tap.
    only_closes(more, page.get_by_label('Add tag'))
    assert page.evaluate('document.activeElement.tagName') != 'SELECT'
    only_closes(more, page.locator('dialog[open]').get_by_role('button', name='Close', exact=True))

    # Dragging beside the menu scrolls the title and presses nothing, nor does it use up a tap.
    writes.clear()
    more.tap()
    menu.wait_for()
    before, finger = state(), context.new_cdp_session(page)
    finger.send('Input.dispatchTouchEvent', dict(type='touchStart', touchPoints=[dict(x=375, y=700)]))
    for y in range(680, 480, -20):
        finger.send('Input.dispatchTouchEvent', dict(type='touchMove', touchPoints=[dict(x=375, y=y)]))
        page.wait_for_timeout(16)
    finger.send('Input.dispatchTouchEvent', dict(type='touchEnd', touchPoints=[]))
    page.wait_for_timeout(200)
    assert state() == before
    assert page.locator('dialog[open]').evaluate(
        'd => Math.max(d.scrollTop, ...[...d.querySelectorAll("*")].map(e => e.scrollTop))') > 0
    if menu.count():
        page.keyboard.press('Escape')
    tap(page, entry('Request S01E03'))
    assert len(writes) == 1, writes

    # File actions of a film.
    page.unroute_all(behavior='wait')

    def film(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if route.request.method not in ('GET', 'HEAD'):
            writes.append((path, None))
            return route.fulfill(json={})
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=False, media=['movies']))
        return route.fallback()

    page.route('**/api/v1/**', film)
    page.goto(f'{ROOT}?qa=taps-files#/movies')
    page.locator('.movie').first.click()
    summary = page.locator('.file-section summary').filter(has_text='Files')
    summary.click()
    actions = page.locator('.file-row button.icon').first
    rename = page.get_by_role('button', name='Preview rename')
    rename.wait_for()
    writes.clear()
    only_closes(actions, rename)
    only_closes(actions, summary)
    assert actions.is_visible(), 'Files stays open'
    tap(page, rename)
    assert len(writes) == 1 and writes[0][0].endswith('/rename'), writes


def mouse_checks(page):
    """With a mouse a click still closes the menu and presses the control."""
    writes = []
    mock_library(page, writes)
    page.goto(f'{ROOT}?qa=taps-mouse#/movies')
    page.get_by_role('button', name='Select', exact=True).click()
    page.locator('.movie').first.click()
    bar = page.get_by_role('group', name='Bulk actions')
    bar.get_by_role('button', name='Tags', exact=True).click()
    page.locator(OPEN).get_by_text('Family').wait_for()
    bar.get_by_role('button', name='Follow', exact=True).click()
    page.wait_for_load_state('networkidle')
    assert not page.locator(OPEN).count()
    assert [body['action'] for _, body in writes] == ['monitor'], writes
