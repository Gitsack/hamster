from datetime import datetime, timedelta, timezone
from urllib.parse import parse_qs, urlsplit
from zoneinfo import ZoneInfo

ROOT = 'http://127.0.0.1:43337/'
FILM = 'The Extraordinarily Long Film About a Harbor in Winter (2026)'
SHOW = 'A Remarkably Long Winter Beside the Harbor'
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
        asked = []
        def calendar(route):
            query = parse_qs(urlsplit(route.request.url).query)
            asked.append(query)
            first = query['start'][0] if 'start' in query else server.isoformat()
            last = query['end'][0] if 'end' in query else '9999'
            route.fulfill(json=[row for row in rows if first <= row['startDate'] <= last])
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
            tab.get_by_role('button', name='Agenda view').click()
            for row in rows:
                line = tab.locator('.release-row').filter(has_text=row['title'])
                state_label = 'Upcoming' if row['upcoming'] else 'Missing'
                if row['mediaType'] == 'movie' and row['daysUntil'] == 0: state_label += ' · Out today'
                assert line.locator('.release-status').inner_text().strip() == state_label, (*where, row['title'])
            fits()
            for button, month in (('Next month', 'April 2026'), ('Previous month', 'March 2026')):
                tab.get_by_role('button', name=button).click()
                tab.wait_for_function("m => document.querySelector('.calendar-jump').firstChild.data === m", arg=month)
            assert asked and all('start' in query and 'end' in query for query in asked), (*where, asked)
            context.close()
