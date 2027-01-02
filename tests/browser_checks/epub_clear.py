from datetime import datetime, timedelta, timezone

from browser_helpers import check_width
from epub_helpers import BOOK, FILE, TITLE, EpubLibrary, reader_of

HOME = 'http://127.0.0.1:43337/'
EXPECTED_ERRORS = [(HOME + 'api/v1/user/resume', 500)]

def check_epub_clear(page):
    library = EpubLibrary()
    old = (datetime.now(timezone.utc) - timedelta(days=40)).isoformat()
    def expired():
        library.marks = [dict(id=FILE, kind='book', item=BOOK, title=TITLE, subtitle='Mara Lind', section='books',
                              at=old, transcode=False, start=42, duration=100, place='1:300', hidden=True)]
    requests, fail = [], []
    def handle(route):
        request = route.request
        if request.method != 'GET':
            requests.append((request.method, request.url.split('/api/v1/')[1]))
            if fail:
                return route.fulfill(status=500, json=dict(error=fail.pop()))
        if '/me/library/' in request.url:
            return route.fulfill(json=dict(saved=False, requested=False, mediaType='book', externalId=BOOK))
        library.handle(route)
    def member(route):
        route.fulfill(json=dict(route.fetch().json(), isAdmin=False))
    asked = []
    def answer(accept):
        def respond(dialog):
            asked.append(dialog.message)
            dialog.accept() if accept else dialog.dismiss()
        page.once('dialog', respond)
    details = page.locator('dialog[open]')
    more = details.get_by_role('button', name='More actions')
    clear = page.get_by_role('button', name='Clear reading position')
    resume = page.get_by_role('button', name=f'Continue {TITLE} at 42%')
    read = page.get_by_role('button', name='Read ' + TITLE, exact=True)
    def open_book(qa):
        page.goto(HOME + '?qa=' + qa + '#/books/' + BOOK)
        resume.wait_for()
        assert 'primary' in resume.get_attribute('class')
        assert not clear.is_visible()
    page.route('**/api/v1/**', handle)
    expired()

    # A second session that has read the book itself, so it keeps its own copy of the place.
    other = page.context.browser.new_context(storage_state=page.context.storage_state(),
                                             viewport=dict(width=1280, height=845))
    try:
        second = other.new_page()
        second.set_default_timeout(12000)
        second.route('**/api/v1/**', library.handle)
        second.goto(HOME + '?qa=clear-second#/books/' + BOOK + '?read')
        reader_of(second)
        second.keyboard.press('ArrowRight')
        second.wait_for_function(
            "Object.entries(localStorage).some(([k, v]) => k.startsWith('hamster.playback') && v.includes('\"synced\":true'))")
        second.keyboard.press('Escape')
        second.get_by_role('button', name='Continue ' + TITLE).wait_for()
        expired()

        # Desktop, by keyboard alone. Cancelling and a failed request both keep the place.
        page.set_viewport_size(dict(width=1280, height=845))
        open_book('clear-desktop')
        more.focus()
        page.keyboard.press('Enter')
        clear.wait_for()
        for _ in range(12):
            if clear.evaluate('e => e === document.activeElement'): break
            page.keyboard.press('Tab')
        assert clear.evaluate('e => e === document.activeElement')
        answer(False)
        page.keyboard.press('Enter')
        page.wait_for_timeout(100)
        assert TITLE in asked[0] and '42%' in asked[0] and 'stays in the library' in asked[0], asked
        assert not requests and library.marks and clear.is_visible()
        answer(True)
        fail.append('Unavailable')
        page.keyboard.press('Enter')
        page.get_by_role('alert').get_by_text('Couldn’t clear the reading position').wait_for()
        assert library.marks and resume.count()
        requests.clear()
        answer(True)
        page.keyboard.press('Enter')
        read.wait_for()
        assert more.evaluate('e => e === document.activeElement')
        page.get_by_role('status').get_by_text('Reading position cleared').wait_for(state='attached')
        assert not clear.count() and not library.marks
        # Nothing but the position was touched.
        assert requests == [('PUT', 'user/resume')], requests
        page.reload()
        read.wait_for()
        more.click()
        page.locator('.item-tools').get_by_role('button', name='Edit').wait_for()
        assert not clear.count()

        # The other session follows after a refresh, and opening the book there starts it over.
        second.reload()
        second.get_by_role('button', name='Read ' + TITLE, exact=True).click()
        reader_of(second)
        assert second.locator('.reader-text').get_attribute('aria-label') == 'Cover'
        assert not library.marks
        # A place the server has not received yet, as after reading offline, is not mistaken for a cleared one.
        second.route('**/api/v1/user/resume', lambda route: route.abort()
                     if route.request.method == 'PUT' else library.handle(route))
        second.keyboard.press('ArrowRight')
        second.keyboard.press('ArrowRight')
        second.wait_for_timeout(400)
        reached = second.locator('.reader-text').get_attribute('aria-label')
        assert reached != 'Cover'
        second.reload()
        reader_of(second)
        assert second.locator('.reader-text').get_attribute('aria-label') == reached
    finally:
        other.close()

    # A member on a phone.
    page.route('**/api/v1/me', member)
    for width in (390, 320):
        expired()
        page.set_viewport_size(dict(width=width, height=800))
        open_book(f'clear-{width}')
        check_width(page)
        more.click()
        box = clear.bounding_box()
        assert box['x'] >= 0 and box['x'] + box['width'] <= width and box['height'] >= 32, box
        assert clear.evaluate('e => e.scrollWidth <= e.clientWidth')
        answer(True)
        clear.click()
        read.wait_for()
        assert not library.marks
        check_width(page)
