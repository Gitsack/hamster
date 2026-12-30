"""The menus of actions: More actions of a title, file actions and the bulk edit menus."""
from urllib.parse import urlsplit

ROOT = 'http://127.0.0.1:43337/'
SHOW = '00000000-0000-0000-0000-000000000002'
LONG = 'Extraordinarilylongprofilenamewithoutanyspaces for the living room and the projector'
ROWS = ['Play all Harbor Lights', 'Find releases', 'Cancel request and save', 'Edit', 'Unfollow',
        'Clear library request', 'Metadata', 'Remove from library']


def mock_menus(page, writes, admin=True, writable=True):
    """A followed, requested show with one file, and a slow-changing library around it."""
    show = dict(id=SHOW, title='Harbor Lights', year=2026, episodeCount=2, downloadedEpisodeCount=1,
                requested=True, monitored=True, seasons=[dict(seasonNumber=1, episodes=[
                    dict(id='e1', episodeNumber=1, title='Arrival', hasFile=True, episodeFileId='f1'),
                    dict(id='e2', episodeNumber=2, title='Return', hasFile=False, requested=True)])])

    def mock(route):
        path = urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if route.request.method not in ('GET', 'HEAD'):
            writes.append((route.request.method, path, route.request.post_data_json))
            if path == 'tvshows/' + SHOW:
                show.update(route.request.post_data_json)
            return route.fulfill(json={})
        if path == 'me':
            return route.fulfill(json=dict(route.fetch().json(), isAdmin=admin))
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=writable, jobs=False, media=['movies', 'tv']))
        if path == 'tvshows':
            return route.fulfill(json=[show])
        if path == 'tvshows/' + SHOW:
            return route.fulfill(json=show)
        if path.startswith('me/library/'):
            return route.fulfill(json=dict(mediaType='tv', provider='tmdb', providerId='1',
                                           saved=False, requested=True))
        if path == 'qualityprofiles':
            return route.fulfill(json=[dict(id='p1', name='HD', mediaType='movies'),
                                       dict(id='p2', name=LONG, mediaType='movies')])
        if path == 'tags':
            return route.fulfill(json=[dict(id='t1', name=LONG, mediaCount=0)])
        return route.fallback()

    page.route('**/api/v1/**', mock)


def open_show(page, query):
    page.goto(f'{ROOT}?qa={query}#/tvshows/{SHOW}')
    page.get_by_role('button', name='More actions').click()
    menu = page.locator('.item-tools:popover-open')
    menu.wait_for()
    page.wait_for_load_state('networkidle')
    return menu


def rows_of(menu):
    return menu.evaluate('''menu => [...menu.querySelectorAll(':scope > :is(a, button)')].map(row => {
        const style = getComputedStyle(row), box = row.getBoundingClientRect()
        const text = document.createRange()
        text.selectNodeContents(row)
        if (row.querySelector('svg')) text.setStartAfter(row.querySelector('svg'))
        const icon = row.querySelector('svg')?.getBoundingClientRect()
        return { name: row.getAttribute('aria-label') || row.innerText.trim(), height: box.height,
            icon: icon && icon.x - box.x, label: text.getBoundingClientRect().x - box.x,
            border: style.borderWidth, background: style.backgroundColor, color: style.color,
            size: style.fontSize, fits: row.scrollWidth <= row.clientWidth }
    })''')


def check_fits(page, menu):
    """Inside the window, and nothing cut off sideways."""
    box, view = menu.bounding_box(), page.evaluate('({width: innerWidth, height: innerHeight})')
    assert box['x'] >= 0 and box['x'] + box['width'] <= view['width'], (box, view)
    assert box['y'] >= 0 and box['y'] + box['height'] <= view['height'], (box, view)
    assert menu.evaluate('m => m.scrollWidth <= m.clientWidth')
    assert all(row['fits'] for row in rows_of(menu)), rows_of(menu)


def check_rows(rows, least=40):
    """One look for every row, whether or not its action is on."""
    assert len({row['icon'] for row in rows}) == 1, rows
    assert max(row['label'] for row in rows) - min(row['label'] for row in rows) < 1, rows
    assert {row['border'] for row in rows} == {'0px'}, rows
    assert {row['background'] for row in rows} == {'rgba(0, 0, 0, 0)'}, rows
    assert len({row['size'] for row in rows}) == 1, rows
    assert min(row['height'] for row in rows) >= least, rows
    *plain, last = rows
    assert len({row['color'] for row in plain}) == 1 and last['color'] != plain[0]['color'], rows


def check_action_menus(page):
    writes = []
    mock_menus(page, writes)
    for theme in ('dark', 'light'):
        page.emulate_media(color_scheme=theme)
        for width, height in ((1280, 845), (390, 844), (320, 568), (844, 390)):
            page.set_viewport_size(dict(width=width, height=height))
            menu = open_show(page, f'menu-{theme}-{width}')
            page.mouse.move(0, 0)
            rows = rows_of(menu)
            assert [row['name'] for row in rows] == ROWS, rows
            check_rows(rows)
            check_fits(page, menu)
            # The last row can be reached where the menu has to scroll.
            remove = menu.get_by_role('button', name='Remove from library')
            remove.scroll_into_view_if_needed()
            assert remove.evaluate('''b => { const r = b.getBoundingClientRect()
                return b.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)) }''')

    # Hover and press fill the row.
    page.set_viewport_size(dict(width=1280, height=845))
    menu = open_show(page, 'menu-keys')
    edit = menu.get_by_role('button', name='Edit', exact=True)
    fill = lambda: edit.evaluate('b => getComputedStyle(b).backgroundColor')
    rest = fill()
    edit.hover()
    hover = fill()
    page.mouse.down()
    pressed = fill()
    # Let go on the edge of the menu, so that nothing is clicked.
    box = menu.bounding_box()
    page.mouse.move(box['x'] + 3, box['y'] + 3)
    page.mouse.up()
    assert len({rest, hover, pressed}) == 3, (rest, hover, pressed)

    # Tab goes through every row in order with a ring that stays inside the menu.
    page.keyboard.press('Escape')
    assert not page.locator('.item-tools:popover-open').count()
    page.get_by_role('button', name='More actions').focus()
    page.keyboard.press('Enter')
    menu.get_by_role('button', name='Metadata').wait_for()
    for name in ROWS:
        page.keyboard.press('Tab')
        focused = page.evaluate('''() => { const b = document.activeElement, s = getComputedStyle(b)
            return [b.getAttribute('aria-label') || b.innerText.trim(), s.outlineStyle, s.outlineWidth, s.outlineOffset] }''')
        assert focused == [name, 'solid', '2px', '-2px'], (name, focused)
    page.keyboard.press('Escape')
    assert page.evaluate("document.activeElement.getAttribute('aria-label')") == 'More actions'
    assert page.locator('dialog[open]').count(), 'Escape closes the menu before the title'

    # The rows still do what they did.
    page.keyboard.press('Enter')
    menu.get_by_role('button', name='Unfollow').click()
    follow = menu.get_by_role('button', name='Follow', exact=True)
    follow.wait_for()
    assert follow.get_attribute('aria-pressed') == 'false'
    assert writes == [('PUT', 'tvshows/' + SHOW, dict(monitored=False))], writes
    page.wait_for_load_state('networkidle')
    page.mouse.move(0, 0)
    check_rows(rows_of(menu))
    menu.get_by_role('button', name='Edit', exact=True).click()
    assert not page.locator('.item-tools:popover-open').count()
    page.unroute_all(behavior='wait')

    # Bulk edit: long names wrap instead of leaving the menu.
    mock_menus(page, writes)
    for width in (1280, 320):
        page.set_viewport_size(dict(width=width, height=700))
        page.goto(f'{ROOT}?qa=menu-bulk-{width}#/movies')
        page.get_by_role('button', name='Select', exact=True).click()
        page.locator('.movie').first.click()
        bar = page.get_by_role('group', name='Bulk actions')
        for name in ('Quality profile', 'Tags'):
            bar.get_by_role('button', name=name, exact=True).click()
            menu = page.locator('.item-tools:popover-open')
            menu.get_by_text(LONG).wait_for()
            check_fits(page, menu)
            page.keyboard.press('Escape')

    # File actions share the look, and touch gets taller rows.
    touch = page.context.browser.new_context(storage_state=page.context.storage_state(), is_mobile=True,
                                             has_touch=True, viewport=dict(width=390, height=844))
    try:
        phone = touch.new_page()
        phone.set_default_timeout(12000)
        mock_menus(phone, writes)
        check_rows(rows_of(open_show(phone, 'menu-touch')), 44)
        phone.goto(f'{ROOT}?qa=menu-files#/movies')
        phone.locator('.movie').first.click()
        phone.locator('.file-section summary').filter(has_text='Files').click()
        phone.locator('.file-row button.icon').first.click()
        menu = phone.locator('.file-actions:popover-open')
        menu.get_by_role('button', name='Remove file').wait_for()
        check_rows(rows_of(menu), 44)
        check_fits(phone, menu)
    finally:
        touch.close()

    # Members keep their own actions only.
    page.unroute_all(behavior='wait')
    mock_menus(page, writes, admin=False)
    menu = open_show(page, 'menu-member')
    assert [row['name'] for row in rows_of(menu)] == [ROWS[0], ROWS[2]], rows_of(menu)
