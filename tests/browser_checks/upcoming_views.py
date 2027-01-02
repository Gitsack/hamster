import json
from datetime import date, timedelta
from urllib.parse import parse_qs, urlsplit

ROOT = 'http://127.0.0.1:43337/'

def check_upcoming_views(page):
    """Calendar and Explore treat films like Movies, with personal requests beside the state."""
    def answer(data):
        return lambda route: route.fulfill(content_type='application/json', body=json.dumps(data))
    role = dict(admin=False)
    page.route('**/api/v1/me', lambda route: route.fulfill(json=dict(route.fetch().json(), isAdmin=role['admin'])))
    page.route('**/api/v1/capabilities', answer(dict(writable=True, jobs=False, media=['movies', 'tv', 'books'])))
    for path in ('for-you', 'recommendations/*'):
        page.route('**/api/v1/' + path, answer(dict(cards=[], lanes=[])))
    page.route('**/api/v1/watch-providers/batch', answer(dict(providers={})))

    # Calendar
    today = date.today()
    # Stay inside the month on screen, so both days have a cell.
    soon = today + timedelta(days=1)
    def release(uid, title, day, media='movie', **more):
        return dict(uid=uid, id=uid, section='movies' if media == 'movie' else 'books', mediaType=media, title=title,
                    startDate=day.isoformat(), hasFile=False, requested=False, downloading=False,
                    upcoming=day > today if media == 'movie' else None,
                    daysUntil=(day - today).days if media == 'movie' else None) | more
    page.route('**/api/v1/calendar?*', answer([
        release('1', 'Asked film', today, requested=True), release('2', 'Plain film', today),
        release('3', 'Owned film', today, hasFile=True, requested=True), release('4', 'Paperback', today, 'book'),
        release('5', 'Later film', soon, requested=True),
        release('6', 'Early copy', soon, hasFile=True, upcoming=False)]))
    def fits():
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), (page.url, page.viewport_size)
    expected = {'Asked film': 'Missing · Out today', 'Plain film': 'Not requested · Out today', 'Owned film': 'On disk',
                'Paperback': 'Upcoming', 'Later film': 'Upcoming', 'Early copy': 'On disk'}
    for theme, width in (('light', 1280), ('dark', 390), ('light', 320)):
        page.emulate_media(color_scheme=theme)
        page.set_viewport_size(dict(width=width, height=844))
        page.goto(f'{ROOT}?qa=views-{width}#/tools/calendar')
        page.get_by_role('button', name='Agenda view').click()
        for title, status in expected.items():
            if title in ('Later film', 'Early copy') and soon.month != today.month:
                continue
            row = page.locator('.release-row').filter(has_text=title)
            assert row.locator('.release-status').inner_text().strip() == status, title
        fits()

    # Explore: the same film for the member who asked, for another member and for an administrator.
    due = dict(releaseDate='2999-03-02', year=2999)
    def entry(status, request=None, **more):
        item = dict(status=status, libraryId='lib', downloadId=None, files=0, total=1) | more
        return item if role['admin'] else item | dict(request=request)
    titles = {'1': 'Asked film', '2': 'Year only', '3': 'Refused film', '4': 'Owned film', '5': 'Plain film'}
    asked = dict(mine=True)
    def items():
        mine = asked['mine']
        return {
            '1': entry('requested' if mine or role['admin'] else 'missing', 'pending' if mine else None, upcoming=due),
            '2': entry('requested', upcoming=dict(releaseDate=None, year=2998)),
            '3': entry('missing', 'declined' if mine else None, upcoming=due),
            '4': entry('available', 'approved' if mine else None, files=1),
            '5': entry('missing')}
    def status(route):
        ids = parse_qs(urlsplit(route.request.url).query)['ids'][0].split(',')
        route.fulfill(json=dict(items={k: v for k, v in items().items() if k in ids}, defaults=None))
    page.route('**/api/v1/me/library/status?*', status)
    page.route('**/api/v1/movies/discover?*', answer(dict(page=1, totalPages=1, results=[
        dict(tmdbId=int(key), title=title, year=2999) for key, title in titles.items()])))
    page.route('**/api/v1/discovery/search?*', answer([
        dict(title=title, year=2999, providerId=key) for key, title in titles.items()]))
    for admin, mine, theme, width in ((False, True, 'light', 390), (False, True, 'dark', 320),
                                      (False, False, 'light', 390), (True, False, 'dark', 1280)):
        role['admin'], asked['mine'] = admin, mine
        page.emulate_media(color_scheme=theme)
        page.set_viewport_size(dict(width=width, height=844))
        page.goto(f'{ROOT}?qa=views-{admin}-{mine}-{width}#/tools/discover/movies')
        first = 'Awaiting approval' if mine else 'Requested' if admin else ''
        names = {'Asked film': ['Upcoming', first], 'Year only': ['Upcoming', 'Requested'],
                 'Refused film': ['Upcoming', 'Declined' if mine else ''], 'Owned film': ['In library'],
                 'Plain film': ['Missing']}
        for title, parts in names.items():
            name = ' · '.join([title, '2999', *filter(None, parts)])
            page.get_by_role('button', name=name, exact=True).first.wait_for()
        tile = page.locator('.poster-tile').filter(has_text='Asked film').first
        badges = tile.locator('.library-status')
        assert badges.count() == (2 if first else 1)
        if first:
            a, b = badges.nth(0).bounding_box(), badges.nth(1).bounding_box()
            assert a['y'] + a['height'] <= b['y'], (a, b)
        assert 'Upcoming · ' in badges.first.get_attribute('title') and '2999' in badges.first.get_attribute('title')
        if not mine and not admin:
            text = page.locator('main').inner_text() + ''.join(page.locator('.poster-tile [title]').evaluate_all(
                'els => els.map(e => e.title)'))
            assert 'Awaiting' not in text and 'Declined' not in text
        fits()

        if admin:
            page.get_by_label('Search catalog').fill('film')
            page.get_by_label('Search catalog').press('Enter')
        else:
            page.goto(f'{ROOT}?qa=views-{admin}-{mine}-{width}#/tools/discover/movies?lookup=1&q=film')
        row = page.locator('.discover-result').filter(has_text='Asked film')
        row.wait_for()
        row.locator('.library-status').first.wait_for()
        texts = row.locator('.library-status').all_inner_texts()
        assert texts[0].startswith('Upcoming · ') and '2999' in texts[0], texts
        assert texts[1:] == ([first] if first else []), texts
        assert page.locator('.discover-result').filter(has_text='Year only').locator(
            '.library-status').first.inner_text() == 'Upcoming · 2998'
        # Its own action stays: open it, or ask when nobody visible to this member did.
        row.get_by_role('link', name='Open Asked film').wait_for()
        fits()
        row.locator('.discover-open').click()
        dialog = page.locator('dialog[open]')
        if not admin:
            dialog.locator('.library-status').first.wait_for()
            assert dialog.locator('.library-status').all_inner_texts() == texts
            assert dialog.get_by_role('button', name='Request Asked film').count() == (0 if mine else 1)
        page.keyboard.press('Escape')
