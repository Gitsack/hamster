def check_floating_tabs(page):
    """The phone tabs float over the page, and nothing ends up stuck behind them."""
    root = 'http://127.0.0.1:43337/'
    state = page.context.storage_state()
    titles = [f'Floating title {n}' for n in range(12)]

    def movies(route):
        row = route.fetch().json()[0]
        route.fulfill(json=[dict(row, title=title, id=f'00000000-0000-0000-0000-00000000f{n:03}')
                            for n, title in enumerate(titles)])

    def capabilities(route):
        route.fulfill(json=dict(route.fetch().json(), writable=True))

    for width, height, scheme in ((320, 568, 'light'), (402, 874, 'dark'), (568, 320, 'light')):
        context = page.context.browser.new_context(
            storage_state=state, viewport=dict(width=width, height=height), has_touch=True, is_mobile=True,
            color_scheme=scheme)
        phone = context.new_page()
        phone.set_default_timeout(12000)
        phone.route('**/api/v1/movies', movies)
        phone.route('**/api/v1/capabilities', capabilities)
        phone.goto(root + f'?qa=floating-{width}#/movies')
        phone.locator('.movie').nth(11).wait_for()
        size = (width, height)
        tabs = phone.get_by_role('navigation', name='Tabs')
        bar = tabs.bounding_box()
        assert (bar['x'], bar['width'], bar['height']) == (12, width - 24, 56), (size, bar)
        assert bar['y'] + bar['height'] == height - 8, (size, bar)
        for tab in tabs.locator(':scope > *').all():
            box = tab.bounding_box()
            assert box['width'] >= 44 and box['height'] >= 44, (size, box)
            assert tab.evaluate('e => e.scrollWidth <= e.clientWidth'), (size, tab.inner_text())
        # The page carries on beside and below the bar, and takes the taps there.
        for x, y in ((5, bar['y'] + 28), (width - 5, bar['y'] + 28), (width / 2, height - 4)):
            assert phone.evaluate('([x, y]) => !document.elementFromPoint(x, y).closest(".tab-bar")', [x, y]), (size, x, y)
        # Moving focus down the page scrolls each title clear of the bar.
        cards = phone.locator('.movie')
        cards.first.focus()
        for _ in range(40):
            phone.keyboard.press('Tab')
            box = phone.evaluate("""() => {
                const card = document.activeElement.closest('.movie')
                if (!card) return null
                const r = document.activeElement.getBoundingClientRect()
                return {bottom: r.bottom, height: r.height}}""")
            if not box:
                break
            # A cover taller than the space between header and tabs cannot fit.
            if box['height'] < bar['y'] - 90:
                assert box['bottom'] <= bar['y'], (size, box, bar)
        # Scrolled to the end, the last title is clear of it.
        phone.evaluate('scrollTo(0, document.documentElement.scrollHeight)')
        last = cards.last.bounding_box()
        assert last['y'] + last['height'] <= bar['y'], (size, last, bar)
        # Bulk actions stay above it.
        phone.evaluate('scrollTo(0, 0)')
        phone.get_by_role('button', name='Select', exact=True).tap()
        bulk = phone.get_by_role('group', name='Bulk actions')
        bulk.wait_for()
        # It sticks inside the list, so a very short screen has to reach the list first.
        phone.evaluate('scrollTo(0, 300)')
        box = bulk.bounding_box()
        assert box['y'] + box['height'] <= bar['y'] - 8, (size, box, bar)
        context.close()
