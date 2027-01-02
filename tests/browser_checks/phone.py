import io
import wave

def check_phone(page):
    """Tabs, chip counts, compact grid, player clearance, dashboard order and season scrolling."""
    root='http://127.0.0.1:43337/'
    original, start = page.viewport_size, page.url
    tabs=page.get_by_role('navigation',name='Tabs')
    audio = io.BytesIO()
    with wave.open(audio, 'wb') as output:
        output.setparams((1, 2, 8000, 0, 'NONE', 'uncompressed'))
        output.writeframes(bytes(160000))
    def movies(route):
        row = route.fetch().json()[0]
        route.fulfill(json=[dict(row, title=f'Phone title {n}', hasFile=n % 2 == 0, requested=n > 3,
                                 id=row['id'] if n == 0 else f'00000000-0000-0000-0000-00000000b{n:03}')
                            for n in range(7)])
    def show(route):
        data = route.fetch().json()
        data['seasons'] = [dict(seasonNumber=n, episodes=[
            dict(episodeNumber=1, title=f'Part {n}', hasFile=True)]) for n in range(1, 7)]
        route.fulfill(json=data)
    tracks=lambda r:r.fulfill(json=[dict(title=f'Song {n}', artist='Daybreak', album='Coastline',
        albumId='album', id='fixture' if n == 0 else f'fixture-{n}') for n in range(30)])
    stream=lambda r:r.fulfill(content_type='audio/wav',body=audio.getvalue())
    routes={'movies':movies,'tvshows/*':show,'tracks/files?*':tracks,'playback/stream/fixture*':stream}
    def fits():
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), (page.url, page.viewport_size)
    def top(locator):
        return locator.bounding_box()['y']
    for path,handler in routes.items():
        page.route('**/api/v1/'+path,handler)
    try:
        for width in (320,390):
            page.set_viewport_size(dict(width=width,height=844))
            page.goto(root+f'?qa=phone-{width}#/movies')
            page.locator('.movie').nth(6).wait_for()
            assert tabs.locator('a,button').all_inner_texts()==['Home','Library','Search','Activity','More']
            assert tabs.get_by_role('link',name='Library').get_attribute('aria-current')=='page'
            assert not page.get_by_role('button',name='Open navigation').is_visible()
            # Every status chip shows its count, not only the selected one.
            chips=page.get_by_role('group',name='Filter library').get_by_role('button')
            assert chips.count()>=4
            for chip in chips.all():
                assert chip.locator('span').is_visible(), chip.inner_text()
                assert chip.evaluate('el=>el.scrollWidth <= el.clientWidth+1'), chip.inner_text()
            page.get_by_role('button',name='Filters',exact=True).click()
            page.get_by_role('button',name='Compact grid').click()
            rows=page.locator('.movie').evaluate_all('els=>els.map(e=>Math.round(e.getBoundingClientRect().top))')
            assert rows[0]==rows[2] and rows[3]>rows[2], rows
            fits()
            page.reload()
            page.locator('.grid.compact .movie').first.wait_for()
            page.get_by_role('button',name='Filters',exact=True).click()
            page.get_by_role('button',name='Poster grid').click()
            assert page.locator('.movie').nth(2).bounding_box()['y'] > top(page.locator('.movie').nth(1))
        # One search: the tab opens the same finder as the header button on wider screens.
        assert page.get_by_role('button',name='Search Hamster').count()==1
        tabs.get_by_role('button',name='Search Hamster').click()
        page.get_by_role('combobox',name='Search Hamster').fill('Silver')
        page.get_by_role('option',name='Silver River Movie').wait_for()
        page.keyboard.press('Escape')
        # Library returns to the last library, and More holds everything else.
        page.locator('.library-toolbar').get_by_role('link',name='TV shows').click()
        tabs.get_by_role('link',name='Activity').click()
        page.wait_for_function("location.hash === '#/tools/activity'")
        tabs.get_by_role('link',name='Library').click()
        page.wait_for_function("location.hash === '#/tvshows'")
        tabs.get_by_role('button',name='More').click()
        page.locator('.nav-drawer').get_by_role('link',name='Calendar').click()
        page.wait_for_function("location.hash === '#/tools/calendar'")
        page.locator('.nav-drawer').wait_for(state='hidden')
        # Season cards past the edge say so, and page into view.
        page.goto(root+'#/tvshows')
        page.locator('.movie').first.click()
        more=page.get_by_role('button',name='More seasons')
        last=page.get_by_role('button',name='Season 6',exact=True)
        more.wait_for()
        strip, below = page.locator('.season-nav').bounding_box(), page.locator('.season-layout > :last-child').bounding_box()
        assert strip['y']+strip['height'] <= below['y'], (strip, below)
        assert not page.get_by_role('button',name='Previous seasons').count()
        for _ in range(6):
            if not more.count(): break
            more.click()
            page.wait_for_timeout(500)
        assert not more.count()
        box=last.bounding_box()
        assert box['x']+box['width'] <= 390, box
        page.get_by_role('button',name='Previous seasons').wait_for()
        page.keyboard.press('Escape')
        # The page ends exactly above the player, which floats 8px above the tabs.
        page.goto(root+'#/tools/tracks')
        page.get_by_role('button',name='Play Song 0',exact=True).click()
        page.get_by_role('button',name='Pause',exact=True).wait_for()
        player=page.get_by_label('Media player')
        page.wait_for_function("""() => {
            const bar = document.querySelector('.player').getBoundingClientRect().height
            const pad = parseFloat(getComputedStyle(document.querySelector('main.wrap')).paddingBottom)
            return Math.abs(pad - 24 - 64 - 8 - bar) <= 1}""")
        box=player.bounding_box()
        assert abs(box['y']+box['height']+8-top(tabs)) <= 1, (box, tabs.bounding_box())
        page.evaluate('scrollTo(0, document.body.scrollHeight)')
        end=page.get_by_text('Song 29',exact=True).bounding_box()
        assert end['y']+end['height'] <= box['y'], (end, box)
        page.get_by_role('button',name='Close player').click()
        page.wait_for_function("getComputedStyle(document.querySelector('main.wrap')).paddingBottom === '88px'")
        # Downloads and library counts come before the shelves on phones, beside them on desktop.
        page.goto(root+'#/tools/overview')
        status=page.get_by_label('Library status')
        page.locator('.home-shelf').first.wait_for()
        assert top(status) < top(page.locator('.home-rows'))
        fits()
        page.set_viewport_size(dict(width=1280,height=844))
        assert status.bounding_box()['x'] > page.locator('.home-rows').bounding_box()['x'] + 300
        page.set_viewport_size(dict(width=640,height=844))
        assert not tabs.is_visible()
        assert page.get_by_role('button',name='Open navigation').is_visible()
    finally:
        for path,handler in routes.items():
            page.unroute('**/api/v1/'+path,handler)
        page.set_viewport_size(original)
        page.goto(start)
        page.locator('.movie').first.wait_for()
