from datetime import datetime, timedelta, timezone
from urllib.parse import parse_qs, urlsplit
from zoneinfo import ZoneInfo

ROOT = 'http://127.0.0.1:43337/'
FILM = 'The Extraordinarily Long Film About a Harbor in Winter (2026)'
SHOW = 'A Remarkably Long Winter Beside the Harbor'
SHOWS = '00000000-0000-0000-0000-00000000060'
# instant, browser zone, server zone, window widths
CASES = {
    'before midnight': ('2026-03-15T23:59', 'UTC', 'UTC', [390]),
    'after midnight': ('2026-03-16T00:01', 'UTC', 'UTC', [1440]),
    'browser ahead': ('2026-03-15T23:30', 'Pacific/Kiritimati', 'UTC', [320, 1440]),
    'browser behind': ('2026-03-15T01:00', 'America/Los_Angeles', 'UTC', [390, 1440]),
    'both ahead of UTC': ('2026-03-15T23:30', 'Pacific/Auckland', 'Pacific/Auckland', [1440]),
    'both behind UTC': ('2026-03-15T01:00', 'America/Los_Angeles', 'America/Los_Angeles', [320]),
}
WORDS = {0: 'Today', 1: 'Tomorrow', 2: 'In 2 days'}

STATES = {-1: 'Missing', 0: 'Airs today', 1: 'Upcoming', 2: 'Upcoming',
          10: 'Requested · Airs today', 11: 'Available', 12: 'Downloading'}

def check_shows(tab, address, server, where):
    """The show page and Watchlist name the same day as Coming soon."""
    def episode(days):
        return dict(id=f'e{days}', episodeNumber=104 + days, title='Lanterns on the Water', hasFile=False, requested=False,
                    airDate=(server + timedelta(days=days)).isoformat(), daysUntil=days)
    def variant(number, **more):
        return episode(0) | dict(id=f'e{number}', episodeNumber=104 + number) | more
    today = [variant(10, requested=True), variant(11, hasFile=True), variant(12, downloading=True)]
    days = [-1, 0, 1, 2]
    def show(first):
        return dict(id=SHOWS + str(first), title=SHOW, episodeCount=4, downloadedEpisodeCount=0,
                    seasons=[dict(seasonNumber=12, episodes=[episode(n) for n in days if n < 0 or n >= first]
                                  + ([] if first else today))])
    tab.route('**/api/v1/tvshows/' + SHOWS + '*', lambda route: route.fulfill(json=show(int(route.request.url[-1]))))
    marked = []
    def mark(route):
        if route.request.method == 'PUT': marked.append(route.request.post_data_json)
        route.fulfill(json=dict(movies=[], shows=[]))
    tab.route('**/api/v1/user/watched', mark)
    tab.route('**/api/v1/user/watched/*', lambda route: route.fulfill(json=[]))
    tab.route('**/api/v1/user/next?*', lambda route: route.fulfill(json=[]))
    tab.route('**/api/v1/user/resume', lambda route: route.fulfill(json=[]))
    tab.route('**/api/v1/me/watchlist', lambda route: route.fulfill(json=dict(items=[
        dict(mediaType='tv', externalId=str(900 + n), title=f'{SHOW} {n}', section='tvshows', id=SHOWS + str(n), year=2020,
             posterUrl=None, genres=None, available=False, inQueue=False, votes=None, createdAt='2026-01-01T00:00:00Z',
             status='saved', releaseDate=(server + timedelta(days=n)).isoformat(), daysUntil=n) for n in WORDS])))
    for first, word in WORDS.items():
        tab.goto(f'{address}#/tvshows/{SHOWS}{first}')
        line = tab.locator('button.episode-upcoming').filter(has_text=f'S12E{104 + first}')
        line.wait_for()
        assert line.locator('strong').inner_text() == word, (*where, first, line.inner_text())
        if first: continue
        # Only the date is known: Airs today all day, whether asked for or not. A file or a download says more.
        for n in STATES:
            state = STATES[n]
            button = tab.get_by_role('button', name=f'S12E{104 + n} · {state}', exact=True)
            assert button.count(), (*where, n, state)
        assert '2 air today · 2 upcoming' in tab.locator('.season-focus small').inner_text(), where
        for n in STATES:
            line = tab.locator('.episode-label').filter(has_text=f'S12E{104 + n} ')
            assert ('Airs today' in line.inner_text()) == (n in (0, 10)), (*where, n, line.inner_text())
        assert tab.evaluate('document.body.scrollWidth <= innerWidth'), (*where, tab.url)
        # A season mark goes by date as well, so it includes today's episodes without a file.
        with tab.expect_request(lambda r: r.method == 'PUT' and r.url.endswith('/user/watched')):
            tab.get_by_role('button', name='Mark Season 12 watched').click()
        assert marked[0]['ids'] == ['e-1', 'e0', 'e10', 'e11', 'e12'], (*where, marked)
    tab.goto(f'{address}#/tools/watchlist')
    for n, word in WORDS.items():
        card = tab.locator('li').filter(has=tab.get_by_text(f'{SHOW} {n}', exact=True))
        assert card.locator('.watch-status-line').inner_text().strip() == word, (*where, n, card.inner_text())
    assert tab.evaluate('document.body.scrollWidth <= innerWidth'), (*where, tab.url)

def check_release_day(page):
    """Films and episodes of one day read the same, by the server's date and not the browser's."""
    state, browser = page.context.storage_state(), page.context.browser
    for number, (name, (instant, browser_zone, server_zone, widths)) in enumerate(CASES.items()):
        now = datetime.fromisoformat(instant).replace(tzinfo=timezone.utc)
        here, server = (now.astimezone(ZoneInfo(zone)).date() for zone in (browser_zone, server_zone))
        rows = []
        for days in (-2, -1, 0, 1, 2):
            row = dict(startDate=(server + timedelta(days=days)).isoformat(), daysUntil=days,
                       hasFile=False, requested=True, downloading=False, art=None)
            rows += [row | dict(uid=f'film{days}', id='film', section='movies', mediaType='movie',
                                title=f'{FILM} {days:+}', upcoming=days > 0),
                     row | dict(uid=f'episode{days}', id='show', section='tvshows', mediaType='episode',
                                title=f'{SHOW} - S12E{104 + days} - Lanterns on the Water', upcoming=days >= 0)]
        # Coming soon leaves these out of its list, so only the Calendar gets them.
        here_already = [rows[5] | dict(uid=f'episode-{key}', title=f'{SHOW} - S12E{number} - Salt', upcoming=key != 'hasFile') | {key: True}
                        for key, number in (('hasFile', 114), ('downloading', 115))]
        asked = []
        def calendar(route):
            query = parse_qs(urlsplit(route.request.url).query)
            asked.append(query)
            first = query['start'][0] if 'start' in query else server.isoformat()
            last = query['end'][0] if 'end' in query else '9999'
            route.fulfill(json=[row for row in rows + here_already * ('start' in query) if first <= row['startDate'] <= last])
        for width in widths:
            where = (name, width)
            context = browser.new_context(storage_state=state, timezone_id=browser_zone,
                color_scheme='dark' if width == 390 else 'light', viewport=dict(width=width, height=844))
            tab = context.new_page()
            tab.set_default_timeout(12000)
            tab.clock.set_fixed_time(now)
            tab.route('**/api/v1/calendar?*', calendar)
            tab.route('**/api/v1/capabilities', lambda route: route.fulfill(
                json=dict(writable=True, jobs=False, media=['movies', 'tv'])))
            def fits():
                assert tab.evaluate('document.body.scrollWidth <= innerWidth'), (*where, tab.url)

            tab.goto(f'{ROOT}?qa=release-day-{number}-{width}#/')
            cards = tab.get_by_role('region', name='Coming soon').locator('li > a')
            cards.first.wait_for()
            shown = [(card.get_attribute('title'), card.locator('small').last.inner_text()) for card in cards.all()]
            assert shown == [(row['title'], WORDS[row['daysUntil']]) for row in rows if row['daysUntil'] >= 0], (*where, shown)
            fits()

            asked.clear()
            tab.goto(f'{ROOT}?qa=release-day-{number}-{width}#/tools/calendar')
            today = tab.locator('.release-grid [aria-current=date] time')
            today.wait_for()
            # The month and its highlighted day stay the reader's own.
            assert today.get_attribute('datetime') == here.isoformat(), where
            chips = tab.locator('.release-entry').evaluate_all('chips => chips.map(chip => chip.title)')
            assert f'{rows[5]["title"]} · Airs today' in chips, (*where, chips)
            tab.get_by_role('button', name='Agenda view').click()
            for row, state_label in zip(here_already, ('On disk', 'Downloading')):
                line = tab.locator('.release-row').filter(has_text=row['title'])
                assert line.locator('.release-status').inner_text().strip() == state_label, (*where, row['title'])
            for row in rows:
                line = tab.locator('.release-row').filter(has_text=row['title'])
                state_label = 'Upcoming' if row['upcoming'] else 'Missing'
                if row['mediaType'] == 'movie' and row['daysUntil'] == 0: state_label += ' · Out today'
                if row['mediaType'] == 'episode' and row['daysUntil'] == 0: state_label = 'Airs today'
                assert line.locator('.release-status').inner_text().strip() == state_label, (*where, row['title'])
            fits()
            for button, month in (('Next month', 'April 2026'), ('Previous month', 'March 2026')):
                tab.get_by_role('button', name=button).click()
                tab.wait_for_function("m => document.querySelector('.calendar-jump').firstChild.data === m", arg=month)
            assert asked and all('start' in query and 'end' in query for query in asked), (*where, asked)
            check_shows(tab, f'{ROOT}?qa=release-day-{number}-{width}', server, where)
            context.close()
