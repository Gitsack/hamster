from urllib.parse import parse_qs, urlparse

ROOT = 'http://127.0.0.1:43337/'
LONG = 'A Remarkably Long Winter Beside the Harbor'

# True when the text matching `part` is painted in full: inside its own box and every
# ancestor that clips. An ellipsis or a hidden overflow over any of it returns False.
PAINTED = """(root, part) => {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
    let node, at = -1
    while ((node = walker.nextNode()) && (at = node.data.indexOf(part)) < 0);
    if (!node) return part + ' is missing'
    const range = document.createRange()
    range.setStart(node, at)
    range.setEnd(node, at + part.length)
    const text = range.getBoundingClientRect()
    if (!text.width) return part + ' is hidden'
    for (let e = node.parentElement; e && e !== root.parentElement; e = e.parentElement) {
        if (getComputedStyle(e).overflowX === 'visible') continue
        const box = e.getBoundingClientRect()
        if (text.left < box.left - 1 || text.right > box.right + 1 || text.bottom > box.bottom + 2)
            return part + ' is cut off by ' + (e.className || e.tagName)
    }
    return true
}"""

def check_long_names(page):
    """Long names shorten before the season, episode number or count beside them."""
    from datetime import date, timedelta

    original = page.viewport_size
    ids = [f'00000000-0000-4000-8000-00000000e{n:03}' for n in range(3)]
    shows = [dict(id=ids[0], title=LONG, network='Paramount+ with Showtime', year=2015, seasonCount=24,
                  episodeCount=456, downloadedEpisodeCount=123),
             dict(id=ids[1], title='Skyline', network=None, year=2020, seasonCount=1,
                  episodeCount=1204, downloadedEpisodeCount=999)]
    for show in shows:
        show.update(genres=[], hasFile=True, requested=False, monitored=True, addedAt='2026-01-01T00:00:00Z')

    def calendar(route):
        params = parse_qs(urlparse(route.request.url).query)
        day = (date.fromisoformat(params['start'][0]) + timedelta(days=14) if 'start' in params
               else date.today() + timedelta(days=2)).isoformat()
        names = [f'{LONG} - S01E02 - Lanterns on the Water', f'{LONG} - S12E104 - Salt']
        route.fulfill(json=[dict(uid=str(n), id=ids[0], section='tvshows', mediaType='episode', title=name,
            startDate=day, hasFile=False, requested=True, downloading=False,
            # The first chip of a day also shows artwork, which has its own layout.
            art='https://image.tmdb.org/t/p/w500/none.jpg') for n, name in enumerate(names)])
    def resume(route):
        route.fulfill(json=[dict(id='file', itemId=ids[0], kind='episode', section='tvshows', title='Salt on the Wind',
            show=LONG, seasonNumber=12, episodeNumber=104, subtitle=LONG, at='2026-01-02T20:00:00Z',
            start=1500, duration=30000, transcode=False, art=None)])
    routes = {
        'calendar?*': calendar,
        'capabilities': lambda r: r.fulfill(json=dict(writable=True, jobs=False, media=['movies', 'tv'])),
        'tvshows': lambda r: r.fulfill(json=shows),
        'user/watched': lambda r: r.fulfill(
            json=dict(movies=[], shows=[dict(id=ids[0], watched=60, available=123)])),
        'user/resume': resume,
        'user/next': lambda r: r.fulfill(json=[]),
        'artwork?*': lambda r: r.fulfill(content_type='image/svg+xml',
            body='<svg xmlns="http://www.w3.org/2000/svg" width="20" height="30"/>'),
    }
    for path, handler in routes.items():
        page.route('**/api/v1/' + path, handler)
    def painted(locator, *parts):
        for part in parts:
            found = locator.evaluate(PAINTED, part)
            assert found is True, (page.viewport_size, page.url, found)
    def fits():
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), (page.viewport_size, page.url)

    # The session these checks share was left in list view, which has no counts on phones.
    page.evaluate("localStorage.setItem('view', 'grid')")
    try:
        for width in (320, 390, 1440):
            page.set_viewport_size(dict(width=width, height=844))
            for theme in ('light', 'dark'):
                page.emulate_media(color_scheme=theme)
                visit = f'{ROOT}?qa=long-{width}-{theme}#/'

                page.goto(visit + 'tvshows')
                card = page.locator('.movie').filter(has_text=LONG)
                card.wait_for()
                painted(card, '123 / 456', '24 seasons')
                painted(page.locator('.movie').filter(has_text='Skyline'), '999 / 1204', '1 season')
                # The full wording stays available to a pointer and in the button's name.
                assert card.get_by_title('123 / 456 episodes').count() == 1
                assert card.get_by_title('Paramount+ with Showtime · 2015 · 24 seasons').count() == 1
                name = card.evaluate('e => e.textContent')
                assert '123 / 456 episodes' in name and 'Showtime · 2015 · 24 seasons' in name, name
                # The count is at the top of the cover, clear of how much has been watched.
                bar = card.get_by_role('progressbar', name='60 of 123 episodes watched')
                count, watched = card.locator('.library-score').bounding_box(), bar.bounding_box()
                assert watched['height'] > 0 and count['y'] + count['height'] < watched['y'], (count, watched)
                fits()

                page.goto(visit)
                playing = page.get_by_role('button', name=f'Resume {LONG} S12E104 Salt on the Wind')
                playing.wait_for()
                painted(playing, 'S12E104', '7 h 55 min left')
                assert playing.locator('progress').is_visible()
                soon = page.get_by_role('region', name='Coming soon').get_by_role('link', name=LONG)
                painted(soon.nth(0), 'S01E02')
                painted(soon.nth(1), 'S12E104', 'In 2 days')
                assert soon.nth(1).get_attribute('title') == f'{LONG} - S12E104 - Salt'
                fits()

                page.goto(visit + 'tools/calendar')
                day = page.locator('.release-grid button').filter(has=page.locator('.release-count'))
                day.wait_for()
                if width == 1440:
                    chips = day.locator('.release-entry')
                    painted(chips.nth(0), 'S01E02')
                    painted(chips.nth(1), 'S12E104')
                    assert f'{LONG} - S12E104 - Salt' in chips.nth(1).get_attribute('title')
                else:
                    painted(day.locator('.release-count'), '2')
                    day.click()
                # The list wraps whole names, and the keyboard reads them from the day itself.
                painted(page.locator('.release-row').nth(1), 'S12E104')
                day.focus()
                page.keyboard.press('ArrowRight')
                page.keyboard.press('ArrowLeft')
                tip = day.get_by_role('tooltip')
                tip.wait_for()
                assert f'{LONG} - S12E104 - Salt' in tip.inner_text()
                assert day.evaluate('e => e === document.activeElement')
                fits()
    finally:
        for path, handler in routes.items():
            page.unroute('**/api/v1/' + path, handler)
        page.emulate_media(color_scheme='null')
        page.set_viewport_size(original)
