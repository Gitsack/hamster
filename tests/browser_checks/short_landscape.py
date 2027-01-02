import io
import wave

def check_short_landscape(page):
    """On a phone held sideways, playing and selecting leave room for the list, and turning keeps both."""
    root = 'http://127.0.0.1:43337/'
    state = page.context.storage_state()
    audio = io.BytesIO()
    with wave.open(audio, 'wb') as output:
        output.setparams((1, 1, 8000, 0, 'NONE', 'uncompressed'))
        output.writeframes(b'\x80' * 8000 * 60)

    def movies(route):
        row = route.fetch().json()[0]
        route.fulfill(json=[dict(row, title=f'Sideways title {n}', id=f'00000000-0000-0000-0000-00000000e{n:03}')
                            for n in range(16)])
    routes = {
        'movies': movies,
        'capabilities': lambda r: r.fulfill(json=dict(r.fetch().json(), writable=True)),
        'tracks/files?*': lambda r: r.fulfill(json=[dict(id='fixture', title='Open Sea', artist='Daybreak',
                                                         album='Coastline', albumId='album')]),
        'playback/stream/fixture*': lambda r: r.fulfill(content_type='audio/wav', body=audio.getvalue()),
    }
    places = """() => {
        const box = (name) => {
            const r = document.querySelector(name)?.getBoundingClientRect()
            return r?.height ? [r.top, r.bottom] : null
        }
        const rows = [...document.querySelectorAll('.movie')].map(e => e.getBoundingClientRect())
        const top = Math.max(0, box('.content-pane > header')[1]), bulk = box('.bulk-bar')
        return {bulk, player: box('.player'), tabs: box('.tab-bar'), last: rows.at(-1).bottom,
                readable: rows.filter(r => r.top >= top - 1 && r.bottom <= bulk[0] + 1).length}}"""
    small = """() => [...document.querySelectorAll('.bulk-bar button, .player :is(.icon, .primary), .tab-bar > *')]
        .filter(e => e.getClientRects().length).map(e => {
            const r = e.getBoundingClientRect()
            const hit = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)
            return [e.ariaLabel || e.innerText, r.width, r.height, e.contains(hit)]})
        .filter(([, width, height, hit]) => width < 44 || height < 44 || !hit)"""
    # Sideways first, then upright, and back again.
    for wide, tall in (((568, 320), (320, 568)), ((844, 340), (390, 664))):
        size = lambda of: dict(width=of[0], height=of[1])
        context = page.context.browser.new_context(
            storage_state=state, viewport=size(wide), has_touch=True, is_mobile=True)
        phone = context.new_page()
        phone.set_default_timeout(12000)
        for path, handler in routes.items():
            phone.route('**/api/v1/' + path, handler)
        phone.goto(root + f'?qa=sideways-{wide[0]}#/tools/tracks')
        phone.get_by_role('button', name='Play Open Sea', exact=True).tap()
        phone.get_by_role('button', name='Pause', exact=True).wait_for()
        phone.evaluate("location.hash = '#/movies'")
        phone.locator('.movie').nth(15).wait_for()
        filters = phone.get_by_role('button', name='Filters', exact=True)
        filters.tap()
        phone.get_by_label('List view').tap()
        filters.tap()
        phone.get_by_role('button', name='Select', exact=True).tap()
        phone.locator('.bulk-bar').wait_for()
        stacked = f"""() => {{
            const at = ({places})()
            return at.bulk[1] <= at.player[0] - 7 && (!at.tabs || at.player[1] <= at.tabs[0] - 7)}}"""
        # Nothing overlaps, even before the page has scrolled.
        phone.wait_for_function(stacked)
        phone.evaluate("""() => {
            const header = document.querySelector('.content-pane > header')
            const pinned = getComputedStyle(header).position === 'sticky' ? header.offsetHeight : 0
            scrollTo(0, scrollY + document.querySelectorAll('.movie')[4].getBoundingClientRect().top - pinned)}""")
        phone.wait_for_function(f'() => ({places})().readable >= 2')
        phone.locator('.movie').nth(4).tap()
        phone.get_by_text('1 selected', exact=True).wait_for()
        assert not phone.evaluate(small), (wide, phone.evaluate(small))
        # What is used less takes the same row on request, so the player stays as tall.
        height = phone.locator('.player').bounding_box()['height']
        sleep = phone.get_by_label('Sleep timer')
        assert not sleep.is_visible()
        more = phone.get_by_role('button', name='More player controls')
        more.tap()
        sleep.wait_for()
        phone.wait_for_function(stacked)
        assert phone.get_by_role('button', name='Mute').is_visible()
        assert phone.locator('.player').bounding_box()['height'] == height
        assert not phone.evaluate(small), (wide, phone.evaluate(small))
        # Focus survives turning the phone, and so do playback and the selection.
        sleep.focus()
        phone.set_viewport_size(size(tall))
        phone.wait_for_function(stacked)
        assert not more.is_visible()
        phone.set_viewport_size(size(wide))
        phone.wait_for_function(stacked)
        assert sleep.evaluate('e => e === document.activeElement && e.checkVisibility()')
        phone.get_by_text('1 selected', exact=True).wait_for()
        phone.get_by_role('button', name='Pause', exact=True).wait_for()
        more.tap()
        # A title that gets the focus is not behind the bulk actions, and the last one clears them.
        phone.locator('.movie').first.focus()
        for _ in range(15):
            phone.keyboard.press('Tab')
            hidden = phone.evaluate(f"""() => {{
                const card = document.activeElement.closest('.movie')
                return card && card.getBoundingClientRect().bottom > ({places})().bulk[0] + 1}}""")
            assert not hidden, (wide, phone.evaluate('document.activeElement.innerText'))
        phone.evaluate('scrollTo(0, document.documentElement.scrollHeight)')
        phone.wait_for_function(f'() => {{ const at = ({places})(); return at.last <= at.bulk[0] + 1 }}')
        assert phone.evaluate('document.body.scrollWidth <= innerWidth'), wide
        context.close()
