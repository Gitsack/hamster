from urllib.parse import urlsplit

from browser_helpers import check_width

EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/requests/approve', 409)] * 4
ROOT = '00000000-0000-0000-0000-0000000000f1'

def check_approve_leftover(page):
    """An approval that could download a file an undo left behind asks first. It says whether the
    file was seen, leads to the folder check, and still lets the administrator approve."""
    def item(kind, external, title, season=None):
        return dict(mediaType=kind, externalId=external, title=title, year=2009, votes=1, status='pending', season=season,
                    createdAt='2026-12-27T10:00:00Z', section=None, id=None, available=False, inQueue=False, posterUrl=None, genres=None)
    items = [item('movie', '409', 'Brass Weather'), item('tv', '7', 'Granite Choir', 1), item('movie', '410', 'Copperline')]
    def found(state, count, *paths):
        return dict(state=state, count=count, paths=paths, folders=[dict(id=ROOT, name='Old collection')])
    warnings = {'409': [found('unknown', 1, 'Brass.mkv'), found('present', 1, 'Brass Weather (2009)/' + 'Brass.Weather.' * 9 + '2009.mkv')],
                '7': [found('present', 5, *('Granite Choir/S01E0%d.mkv' % n for n in (1, 2, 3)))], '410': []}
    sent, checks = [], []
    def mock(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=True, media=['movies', 'tv']))
        if path == 'requests/pending':
            return route.fulfill(json=dict(items=items))
        if path == 'imports/folders':
            if route.request.method == 'POST': checks.append(route.request.post_data_json)
            return route.fulfill(json=dict(roots=[dict(id='other', name='Other', path='/media/other', media=None),
                                                  dict(id=ROOT, name='Old collection', path='/media/old', media=None)], checks=[], lookup=True))
        if path == 'requests/approve':
            body = route.request.post_data_json
            sent.append(body)
            left = warnings[body['externalId']]
            if left and body.get('leftover') != left[-1]['state']:
                # The storage is back after the first look, so what was accepted no longer covers it.
                now = left[0] if 'leftover' not in body else left[-1]
                return route.fulfill(status=409, json=dict(error='A library folder may still hold this title.', leftover=now))
            items[:] = [i for i in items if i['externalId'] != body['externalId']]
            return route.fulfill(json=dict(id=ROOT))
        return route.fallback()
    def approve(name):
        page.locator('.watchlist li').filter(has=page.get_by_text(name, exact=True)).get_by_role('button', name='Approve').click()
    def fits(sheet):
        for width, scheme in ((320, 'dark'), (390, 'light'), (1280, 'light'), (1280, 'dark')):
            page.set_viewport_size(dict(width=width, height=844))
            page.emulate_media(color_scheme=scheme)
            check_width(page)
            assert sheet.evaluate('el => el.scrollWidth <= el.clientWidth + 1'), width
    page.route('**/api/v1/**', mock)
    try:
        page.goto('http://127.0.0.1:43337/?qa=leftover#/tools/watchlist/pending')
        # No file is left: approved at once.
        approve('Copperline')
        page.get_by_text('Copperline approved.', exact=True).wait_for()
        assert 'leftover' not in sent[-1]

        # Not seen is not the same as gone, and never shown as found.
        approve('Brass Weather')
        sheet = page.get_by_role('dialog', name='Folder could not be checked')
        sheet.get_by_text('The storage may be disconnected').wait_for()
        assert not sheet.get_by_text('just found').count()
        fits(sheet)
        # Seen after all: asks again instead of approving.
        sheet.get_by_role('button', name='Approve anyway').click()
        sheet = page.get_by_role('dialog', name='Already in your folder')
        sheet.get_by_text('Hamster just found a file of Brass Weather.').wait_for()
        assert sent[-1]['leftover'] == 'unknown' and len(items) == 2
        fits(sheet)
        # Closing changes nothing.
        page.keyboard.press('Escape')
        sheet.wait_for(state='detached')
        assert len(items) == 2 and len(sent) == 3
        warnings['409'].pop(0)
        warnings['409'][0]['state'] = 'changed'
        approve('Brass Weather')
        sheet = page.get_by_role('dialog', name='Maybe still in your folder')
        sheet.get_by_text('cannot tell whether it is still this title').wait_for()
        sheet.get_by_role('button', name='Approve anyway').click()
        page.get_by_text('Brass Weather approved.', exact=True).wait_for()
        assert sent[-1]['leftover'] == 'changed' and not page.locator('dialog[open]').count()

        # The way to the file: the right folder is chosen, and nothing starts by itself.
        approve('Granite Choir')
        sheet = page.get_by_role('dialog', name='Already in your folder')
        sheet.get_by_text('Hamster just found 5 files of Granite Choir.').wait_for()
        for text in ('and 2 more', 'approve this request to get only those'):
            sheet.get_by_text(text).wait_for()
        fits(sheet)
        sheet.get_by_role('button', name='Check Old collection').click()
        start = page.get_by_role('button', name='Check folder')
        start.wait_for()
        assert page.get_by_label('Library folder').input_value() == ROOT
        assert start.is_enabled() and not checks and len(items) == 1
    finally:
        page.unroute('**/api/v1/**', mock)
