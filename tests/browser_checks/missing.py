import re
from urllib.parse import parse_qs, urlparse

def check_missing(page):
    original = page.viewport_size
    checked = lambda phase, **more: dict(checkedAt='2026-01-01T10:00:00Z', phase=phase, **more)
    def row(id, title, subtitle, section='tvshows', group='show', total=3, season=1, **more):
        return dict(section=section, id=group, itemId=id, title=title, subtitle=subtitle, art=None,
                    groupId=group, groupTitle='Skyline' if section == 'tvshows' else 'Atlas',
                    groupTotal=total, season=season, seasonTotal=2 if season == 1 else 1,
                    downloading=False, search=None) | more
    rows = [
        row('e2', 'Skyline', 'S1 E2 · Harbor', search=checked('skipped', skipped={})),
        row('e10', 'Skyline', 'S1 E10 · Return', downloading=True),
        row('e1', 'Skyline', 'S2 E1 · North', season=2),
        row('a1', 'Aurora', 'Atlas', section='albums', group='artist', total=2, season=None),
        row('a2', 'Zenith', 'Atlas', section='albums', group='artist', total=2, season=None),
    ]
    upgrade = row('m1', 'River', '2024', section='movies', group='film', total=1, season=None,
                  quality='Web 720p', cutoff='Web 1080p')
    posts = []
    run = dict(running=False, total=4, done=4, found=1, sent=0, current=None, message=None)
    state = dict(run=None)
    def mock(route):
        path = urlparse(route.request.url).path.removeprefix('/api/v1/')
        if path == 'capabilities':
            data = dict(writable=True, jobs=False, media=['movies', 'tv', 'music', 'books'])
        elif path == 'missing':
            data = dict(items=rows, total=len(rows))
        elif path == 'missing/cutoff':
            assert parse_qs(urlparse(route.request.url).query)['sections'] == ['movies,tvshows']
            data = dict(items=[upgrade], total=1)
        elif path == 'missing/search':
            posts.append((path, route.request.post_data_json))
            data = dict(found=True, title='Skyline', confirmToken='token', client=dict(name='Primary client'),
                        release=dict(title='Skyline.S02E01.1080p.WEB', score=2000, indexer='Source',
                                     quality=dict(name='Web 1080p')))
        elif path == 'missing/search-all':
            if route.request.method == 'POST':
                posts.append((path, route.request.post_data_json))
                state['run'] = run
                data = run | dict(running=True, done=0, found=0, current='e2')
            else:
                data = state['run']
        elif path == 'automation/confirm':
            posts.append((path, route.request.post_data_json))
            rows[2]['search'] = checked('queued', client='Primary client')
            data = dict(grabbed=True)
        else:
            return route.fallback()
        route.fulfill(json=data)
    page.route('**/api/v1/**', mock)
    page.goto('http://127.0.0.1:43337/?qa=missing#/tools/missing')
    page.reload()
    show = page.get_by_role('region', name='Skyline', exact=True)
    show.wait_for()
    # One heading per show, with its seasons, instead of a row per episode.
    assert page.locator('.wanted').get_by_text('Skyline', exact=True).count() == 1
    assert [h.replace('\n', ' ') for h in show.locator('h3').all_inner_texts()] == ['Season 1 · 2', 'Season 2 · 1']
    assert show.locator('.wanted-row a').all_inner_texts()[:2] == ['E2 · Harbor', 'E10 · Return']
    page.get_by_role('region', name='Atlas', exact=True).get_by_text('Albums · 2 missing').wait_for()
    show.get_by_text(re.compile('^Last searched .* · No releases found$')).wait_for()
    assert not page.get_by_role('button', name='Search now for Skyline S1 E10 · Return').count()
    # The list lines up with the tabs above it.
    left = lambda selector: page.locator(selector).first.bounding_box()['x']
    page.set_viewport_size({'width': 1440, 'height': 900})
    assert abs(left('.library-toolbar') - left('.wanted-groups')) < 1
    page.get_by_role('button', name='Search now for Skyline S2 E1 · North').click()
    match = page.locator('.wanted-match')
    match.get_by_text('Skyline.S02E01.1080p.WEB').wait_for()
    assert posts == [('missing/search', dict(itemId='e1'))]
    page.set_viewport_size({'width': 390, 'height': 844})
    assert page.evaluate('document.documentElement.scrollWidth <= innerWidth')
    match.get_by_role('button', name='Download').click()
    show.get_by_text(re.compile('^Last searched .* · Sent to Primary client$')).wait_for()
    assert posts.pop() == ('automation/confirm', dict(confirmToken='token'))
    # A run covers the visible titles, except those already downloading.
    page.get_by_role('button', name='Search all visible').click()
    page.get_by_text('Searched 4 of 4 · 1 to review').wait_for()
    assert posts.pop() == ('missing/search-all', dict(itemIds=['e2', 'e1', 'a1', 'a2']))
    page.get_by_role('button', name='Cutoff unmet').click()
    page.get_by_text('Movies · 2024 · Web 720p, cutoff Web 1080p').wait_for()
    assert page.url.endswith('?view=cutoff')
    page.unroute('**/api/v1/**', mock)
    page.set_viewport_size(original)
