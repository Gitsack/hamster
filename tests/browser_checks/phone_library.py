ROOT = 'http://127.0.0.1:43337/'
# The furthest down a phone's first cover may start, with the usual 390x787 window.
FIRST_COVER = dict(movies=255, tvshows=255, albums=300, artists=300, books=350, authors=350)

def check_phone_library(page):
    """Covers start high on phones, and everything behind Filters stays reachable and clearable."""
    ids = [f'00000000-0000-4000-8000-00000000d{n:03}' for n in range(12)]
    kinds = ('ebook', 'audiobook', 'comic')
    sorts = []
    def library(section):
        def respond(route):
            route.fulfill(json=[dict(id=key, title=f'Title {n:02}', name=f'Title {n:02}', year=1985 + n,
                genres=['Fiction' if n % 2 else 'History'], requested=n == 4,
                hasFile=n < 6, file=dict(id=key, path=f'{n}.epub', size=1, format='EPUB') if n < 6 else None,
                trackCount=2, fileCount=n % 3, episodeCount=2, downloadedEpisodeCount=n % 3,
                kind=dict(books=kinds[n % 3] if n > 7 else 'ebook',
                          authors='manga' if n > 7 else 'author').get(section))
                for n, key in enumerate(ids)])
        return respond
    def capabilities(route):
        route.fulfill(json=dict(route.fetch().json(), writable=True))
    def save_sort(route):
        sorts.append(route.request.post_data_json)
        route.fulfill(json={})
    routes = {'capabilities': capabilities, 'user/library-sort': save_sort, 'books?library=1': library('books'),
              # Albums with files but no cover ask the server for the embedded one.
              'playback/artwork/*': lambda route: route.fulfill(content_type='image/svg+xml',
                  body='<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>')}
    routes.update({name: library(name) for name in ('movies', 'tvshows', 'albums', 'artists', 'authors')})
    for path, handler in routes.items():
        page.route('**/api/v1/' + path, handler)
    cards = page.locator('.movie')
    filters = page.locator('.library-refine')
    panel = page.locator('#library-refinements')
    tabs = page.get_by_role('group', name='Filter library')
    def visit(section, query):
        page.goto(f'{ROOT}?qa=phone-library-{query}#/{section}')
        cards.first.wait_for()
    def fits():
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), (page.url, page.viewport_size)
    def focused(locator):
        return locator.evaluate('el => el === document.activeElement')
    def tall(locator, least=40):
        sizes = [(item.inner_text(), item.bounding_box()) for item in locator.all() if item.is_visible()]
        assert sizes and all(box['height'] >= least and box['width'] >= least for _, box in sizes), sizes

    for theme in ('light', 'dark'):
        page.emulate_media(color_scheme=theme)
        for width in (390, 320):
            page.set_viewport_size(dict(width=width, height=787))
            for section, limit in FIRST_COVER.items():
                visit(section, f'{theme}-{width}')
                assert page.get_by_role('searchbox').is_visible()
                assert tabs.is_visible()
                top = cards.first.bounding_box()['y']
                assert top <= limit, (section, width, top)
                fits()
            # Books: what moved behind Filters is there, large enough to tap.
            visit('books', f'{theme}-{width}-panel')
            for name in ('Sort books', 'Genre', 'Decade', 'List view', 'Files only', 'Pick for me'):
                assert not page.get_by_label(name, exact=True).or_(
                    page.get_by_role('button', name=name, exact=True)).count(), name
            tall(page.locator('.library-collection .toolbar > :is(button, .search)'), 44)
            tall(page.locator('.library-collection .choice-row > button'))
            # The keyboard opens the panel, and the next stops run through to it.
            filters.focus()
            page.keyboard.press('Enter')
            assert filters.get_attribute('aria-expanded') == 'true'
            tall(panel.locator('select, button'))
            assert panel.evaluate('el => el.scrollWidth <= el.clientWidth')
            fits()
            page.get_by_label('Sort books').focus()
            page.keyboard.press('Tab')
            assert focused(page.get_by_label('Genre', exact=True))
            filters.click()

    page.emulate_media(color_scheme=None)
    page.set_viewport_size(dict(width=390, height=787))
    visit('books', 'behaviour')
    # Sorting still works and is saved.
    filters.click()
    page.get_by_label('Sort books').select_option('Name (Z–A)')
    cards.first.filter(has_text='Title 11').or_(cards.first.filter(has_text='Title 09')).wait_for()
    page.wait_for_timeout(100)
    assert sorts == [dict(view='books', sort='Name (Z–A)')], sorts
    page.get_by_label('Sort books').select_option('Name (A–Z)')
    # Every choice is counted and named once the panel closes.
    total = cards.count()
    page.get_by_label('Genre', exact=True).select_option('Fiction')
    page.get_by_label('Decade', exact=True).select_option('1980')
    page.get_by_role('button', name='Files only', exact=True).click()
    page.get_by_role('button', name='Filters (3)', exact=True).click()
    active = page.get_by_role('group', name='Active filters')
    assert active.get_by_role('button').all_inner_texts() == ['Files only', 'Fiction', '1980s', 'Clear filters']
    tall(active.get_by_role('button'))
    fits()
    # Each goes on its own, and focus stays next to them.
    active.get_by_role('button', name='Remove Fiction').click()
    page.get_by_role('button', name='Filters (2)', exact=True).wait_for()
    assert focused(filters)
    # Files only is remembered, so a later visit has to show it as well.
    page.reload()
    active.get_by_role('button', name='Remove Files only').wait_for()
    active.get_by_role('button', name='Clear filters').click()
    page.get_by_role('button', name='Filters', exact=True).wait_for()
    assert focused(filters)
    assert not active.is_visible()
    assert cards.count() == total
    # The last tab scrolls into view when the keyboard reaches it, without moving the page.
    page.set_viewport_size(dict(width=320, height=787))
    last = tabs.get_by_role('button').last
    last.focus()
    page.keyboard.press('Enter')
    box = last.bounding_box()
    assert box['x'] >= 16 and box['x'] + box['width'] <= 305, box
    assert page.evaluate('scrollY') == 0
    # It is still in view after a reload.
    page.reload()
    cards.first.wait_for()
    box = last.bounding_box()
    assert last.get_attribute('aria-pressed') == 'true'
    assert box['x'] >= 16 and box['x'] + box['width'] <= 305, box
    tabs.get_by_role('button').first.click()
    # Bulk selection starts from the search row.
    page.get_by_role('button', name='Select', exact=True).click()
    cards.first.click()
    page.get_by_role('group', name='Bulk actions').get_by_text('1 selected').wait_for()
    page.keyboard.press('Escape')
    # Wider screens keep these controls in the toolbar, with the genre chosen on the phone.
    filters.click()
    page.get_by_label('Genre', exact=True).select_option('Fiction')
    page.set_viewport_size(dict(width=1280, height=845))
    toolbar = page.locator('.library-collection .toolbar')
    assert toolbar.get_by_label('Genre', exact=True).input_value() == 'Fiction'
    for name in ('Sort books', 'List view', 'Files only', 'Pick for me'):
        toolbar.get_by_label(name, exact=True).or_(
            toolbar.get_by_role('button', name=name, exact=True)).wait_for()
    assert toolbar.get_by_role('button', name='Filters', exact=True).is_visible()
    page.evaluate("localStorage.removeItem('library.view.books'); localStorage.removeItem('library.books')")
