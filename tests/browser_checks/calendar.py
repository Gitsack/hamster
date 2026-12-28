from urllib.parse import parse_qs, urlparse

def check_calendar(page):
    from datetime import date, timedelta

    original = page.viewport_size
    start = page.url
    title = 'A Remarkably Long Winter Beside the Harbor - S01E02 - Lanterns on the Water'
    queries = []
    def release(uid, name, day, **state):
        return dict(dict(uid=uid, id='local', section='tvshows', mediaType='episode', title=name,
                         startDate=day, hasFile=False, requested=False, downloading=False), **state)
    def mock(route):
        params = parse_qs(urlparse(route.request.url).query)
        queries.append(params['unmonitored'][0])
        # Two weeks into the grid is always inside the month on screen.
        middle = date.fromisoformat(params['start'][0]) + timedelta(days=14)
        day, outside = middle.isoformat(), params['start'][0]
        items = [release('1', title, day, requested=True),
                 release('2', 'Owned', day, requested=True, hasFile=True),
                 release('3', 'Fetching', day, requested=True, downloading=True),
                 release('4', 'Ignored', day),
                 release('5', 'Edge', outside, requested=True)]
        route.fulfill(json=[i for i in items if params['unmonitored'][0] == 'true' or i['requested']])
    # Resolve any CSS color through a canvas and return the lowest WCAG ratio in the grid.
    contrast = """selectors => {
        const context = document.createElement('canvas').getContext('2d', {willReadFrequently: true})
        const paint = colors => {
            context.clearRect(0, 0, 1, 1)
            for (const color of colors) { context.fillStyle = color; context.fillRect(0, 0, 1, 1) }
            return [...context.getImageData(0, 0, 1, 1).data].slice(0, 3)
        }
        const light = rgb => rgb.map(v => v / 255).map(v => v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4)
            .reduce((sum, v, i) => sum + v * [.2126, .7152, .0722][i], 0)
        return [...document.querySelectorAll(selectors)].filter(el => el.getClientRects().length).map(el => {
            const layers = []
            for (let e = el; e; e = e.parentElement) layers.unshift(getComputedStyle(e).backgroundColor)
            const [a, b] = [light(paint(layers)), light(paint([...layers, getComputedStyle(el).color]))]
            return [Math.round((Math.max(a, b) + .05) / (Math.min(a, b) + .05) * 100) / 100,
                    el.textContent.trim() || el.dataset.status || el.tagName]
        })
    }"""
    page.route('**/api/v1/calendar?*', mock)
    page.set_viewport_size({'width': 1440, 'height': 900})
    try:
        page.goto('http://127.0.0.1:43337/#/tools/calendar')
        only = page.get_by_label('Only requested')
        only.wait_for()
        # Everything is on the calendar until the user narrows it down.
        assert not only.is_checked()
        page.get_by_role('button', name='Previous month').click()
        chip = page.locator('.release-entry').filter(has_text=title)
        chip.wait_for()
        assert set(queries) == {'true'}, queries

        # Each chip has its own status icon, explained by the legend.
        legend = page.get_by_role('list', name='Status legend')
        assert legend.locator('li').all_inner_texts() == [
            'On disk', 'Downloading', 'Missing', 'Upcoming', 'Not requested']
        cell = page.locator('.release-grid button').filter(has=chip)
        assert cell.locator('.release-entry').evaluate_all('es => es.map(e => e.dataset.status)') == [
            'missing', 'owned', 'downloading']
        icon = "e => e.querySelector('svg').innerHTML"
        assert chip.evaluate(icon) == legend.locator('li').nth(2).evaluate(icon)
        assert page.locator('.release-entry').evaluate_all(
            "es => new Set(es.map(e => e.querySelector('svg').innerHTML)).size") == 3

        # A pointer reads the whole title from the chip, the keyboard from the focused day.
        assert chip.get_attribute('title') == title + ' · Missing'
        tip = cell.get_by_role('tooltip')
        assert not tip.is_visible()
        cell.click()
        assert not tip.is_visible()
        page.keyboard.press('ArrowRight')
        page.keyboard.press('ArrowLeft')
        tip.wait_for()
        assert tip.locator('.release-status').all_inner_texts() == [
            'Missing', 'On disk', 'Downloading', 'Not requested']
        assert title in tip.inner_text()
        assert cell.get_attribute('aria-describedby') == tip.get_attribute('id')
        assert tip.evaluate("""e => { const r = e.getBoundingClientRect()
            return r.left >= 0 && r.right <= innerWidth && r.width > 150
                && e.contains(document.elementFromPoint(r.left + 20, r.top + 20)) }""")
        page.keyboard.press('Escape')
        tip.wait_for(state='hidden')

        # Day numbers, chips and labels are readable in both themes, also outside the month.
        text = '.release-grid time, .release-grid small, .release-entry > span:last-child, .releases .release-status'
        for scheme in ('light', 'dark'):
            page.emulate_media(color_scheme=scheme)
            assert page.locator('[data-outside=true] time').count()
            low = [found for found in page.evaluate(contrast, text) if found[0] < 4.5]
            assert not low, (scheme, low)
            low = [found for found in page.evaluate(contrast, '.release-entry > svg') if found[0] < 3]
            assert not low, (scheme, low)
        page.emulate_media(color_scheme='light')

        # Phones have no room for chips: the day keeps its count and one icon per status.
        page.set_viewport_size({'width': 390, 'height': 844})
        count = cell.locator('.release-count')
        assert count.is_visible() and not chip.is_visible()
        assert count.inner_text().strip() == '4'
        assert count.locator('svg').evaluate_all('es => es.map(e => e.dataset.status)') == [
            'owned', 'downloading', 'missing', 'unrequested']
        assert page.evaluate('document.body.scrollWidth <= window.innerWidth')
        assert cell.evaluate('e => e.scrollWidth <= e.clientWidth')
        page.set_viewport_size({'width': 1440, 'height': 900})

        # Nothing is overdue before its release date.
        for _ in range(2):
            page.get_by_role('button', name='Next month').click()
        chip.wait_for()
        assert chip.get_attribute('data-status') == 'upcoming'

        # The choice survives a reload, for this user only.
        queries.clear()
        only.check()
        page.locator('.release-tip').filter(has_text='Ignored').wait_for(state='detached')
        page.reload()
        only.wait_for()
        assert only.is_checked() and set(queries) == {'false'}, queries
        keys = page.evaluate("Object.keys(localStorage).filter(k => k.startsWith('hamster.calendar.requested.'))")
        assert len(keys) == 1 and len(keys[0].rsplit('.', 1)[1]) == 36, keys
        page.evaluate('key => localStorage.removeItem(key)', keys[0])
    finally:
        page.unroute('**/api/v1/calendar?*', mock)
        page.emulate_media(color_scheme='null')
        page.set_viewport_size(original)
        page.goto(start)
        page.locator('.movie').first.wait_for()
