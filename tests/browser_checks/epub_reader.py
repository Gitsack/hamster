import re

from epub_helpers import BOOK, FILE, TITLE, VISIBLE, EpubLibrary, chapter, reader_of

HOME = 'http://127.0.0.1:43337/'
DOWNLOAD = '/api/v1/files/books/' + FILE + '/download'
EXPECTED_ERRORS = [(HOME + 'api/v1/playback/book/' + FILE + '/epub', 422)] * 2

ARABIC = ('<html xmlns="http://www.w3.org/1999/xhtml"><head><title/></head><body><h1>الميناء</h1>'
          + '<p>استيقظ الميناء ببطء. جاءت النوارس أولا ثم المخبز في الزاوية وأخيرا العبارة القديمة.</p>' * 30
          + '</body></html>')

def check_epub_reader(page):
    original = page.viewport_size
    library = EpubLibrary()
    page.route('**/api/v1/**', library.handle)
    stage = page.locator('.reader-text')
    percent = page.locator('.reader-percent')
    first = lambda: page.evaluate(VISIBLE)[:40]
    def open_book(qa):
        page.goto(HOME + '?qa=' + qa + '#/books/' + BOOK + '?read')
        return reader_of(page)
    def tap(where):
        box = stage.bounding_box()
        page.mouse.click(box['x'] + box['width'] * where, box['y'] + box['height'] * .97)
    def swipe(dx):
        stage.evaluate("""(e, dx) => {
            const touch = x => new Touch({identifier: 1, target: e, clientX: x, clientY: 400})
            e.dispatchEvent(new TouchEvent('touchstart', {bubbles: true, touches: [touch(200)], changedTouches: [touch(200)]}))
            e.dispatchEvent(new TouchEvent('touchend', {bubbles: true, touches: [], changedTouches: [touch(200 + dx)]}))
        }""", dx)
    def left():
        return stage.evaluate('e => Math.round(Math.abs(e.scrollLeft) / e.clientWidth * 100) / 100')
    def saved(check):
        for _ in range(60):
            if check(library.marks): return
            page.wait_for_timeout(50)
        raise AssertionError(library.marks)
    try:
        page.set_viewport_size(dict(width=390, height=844))
        page.goto(HOME + '?qa=epub#/books/' + BOOK)
        page.get_by_role('button', name='Read ' + TITLE, exact=True).click()
        reader = reader_of(page)
        chapter(page, 'Cover')
        page.wait_for_function("""() => {
            const img = document.querySelector('.reader-flow').shadowRoot.querySelector('img')
            return img?.alt === 'A harbour below green hills' && img.naturalWidth && img.offsetHeight > 100 }""")
        # Opening a book is not reading it. A save would follow within 300 ms.
        page.wait_for_timeout(500)
        assert not library.saves
        # Tap zones, swipes and keys turn pages as they do in comics.
        tap(.9)
        chapter(page, TITLE)
        assert reader.locator('.reader-title small').inner_text() == TITLE
        assert first().startswith(TITLE.replace(' ', '')), first()
        assert left() == 0
        tap(.9)
        assert left() == 1
        swipe(-120)
        assert left() == 2
        swipe(120)
        tap(.1)
        assert left() == 0
        page.keyboard.press('ArrowRight')
        page.keyboard.press(' ')
        page.keyboard.press('PageDown')
        assert left() == 3
        page.keyboard.press('Shift+ ')
        assert left() == 2
        # Showing the controls does not move the text.
        before = page.evaluate(VISIBLE)
        tap(.5)
        assert not reader.locator('.reader-bar').count()
        assert page.evaluate(VISIBLE) == before
        assert re.fullmatch(r'\d+%', percent.inner_text())
        page.keyboard.press('Tab')
        assert reader.locator('.reader-bar').count() == 2
        assert page.evaluate(VISIBLE) == before
        share = int(percent.inner_text()[:-1])
        saved(lambda marks: marks and marks[0]['start'] == share and marks[0]['duration'] == 100)
        assert library.marks[0]['place'].startswith('1:'), library.marks

        # The same words stay on the screen after changing the text and the window.
        words = first()
        place = library.marks[0]['place']
        reader.get_by_role('button', name='Reading options').click()
        for _ in range(3):
            reader.get_by_role('button', name='Larger text').click()
        reader.get_by_role('button', name='Sans', exact=True).click()
        assert stage.locator('.reader-flow').evaluate('e => getComputedStyle(e).fontSize') == '24px'
        assert words[:20] in page.evaluate(VISIBLE)
        for group, choice in [('Line spacing', 'Wide'), ('Margins', 'Narrow')]:
            reader.get_by_role('group', name=group).get_by_role('button', name=choice).click()
            assert words[:20] in page.evaluate(VISIBLE), (group, choice)
        assert reader.evaluate('d => d.scrollWidth <= d.clientWidth')
        colours = set()
        for theme in ('Light', 'Sepia', 'Dark'):
            reader.get_by_role('button', name=theme, exact=True).click()
            colours.add(stage.evaluate('e => getComputedStyle(e).backgroundColor'))
        assert len(colours) == 3, colours
        page.keyboard.press('Escape')
        reader.wait_for(state='detached')
        assert (library.marks[0]['start'], library.marks[0]['place']) == (share, place), library.marks
        page.get_by_role('button', name=f'Continue {TITLE} at {share}%').wait_for()

        # Another device has its own look but the same place.
        page.evaluate("() => { for (const k of Object.keys(localStorage)) if (k.startsWith('hamster.playback')) localStorage.removeItem(k) }")
        page.set_viewport_size(dict(width=1440, height=900))
        reader = open_book('epub-desktop')
        chapter(page, TITLE)
        assert words[:20] in page.evaluate(VISIBLE), (words, page.evaluate(VISIBLE))
        # The look was remembered here.
        assert reader.locator('.reader-frame').get_attribute('data-paper') == 'dark'
        assert stage.locator('.reader-flow').evaluate('e => getComputedStyle(e).fontSize') == '24px'
        for size in ((820, 1180), (390, 844), (1440, 900)):
            page.set_viewport_size(dict(width=size[0], height=size[1]))
            page.wait_for_timeout(150)
            assert words[:20] in page.evaluate(VISIBLE), size

        # Contents, a footnote and the way back.
        reader.get_by_role('button', name='Contents', exact=True).click()
        contents = reader.get_by_role('navigation', name='Contents')
        assert contents.locator('[aria-current=location]').inner_text() == TITLE
        page.keyboard.press('Escape')
        contents.wait_for(state='detached')
        reader.get_by_role('button', name='Contents', exact=True).click()
        contents.get_by_role('button', name='Evening').click()
        chapter(page, 'Evening')
        assert 'Evening' in page.evaluate(VISIBLE)
        reader.get_by_role('button', name='Contents', exact=True).click()
        contents.get_by_role('button', name=TITLE).click()
        chapter(page, TITLE)
        stage.get_by_role('link', name='1', exact=True).click()
        chapter(page, 'Notes')
        assert 'areinvented' in page.evaluate(VISIBLE)
        reader.get_by_role('button', name='Go back').click()
        chapter(page, TITLE)
        assert first().startswith(TITLE.replace(' ', ''))
        # A place chosen on the slider shows a whole page.
        reader.get_by_role('slider', name='Position in the book').fill('25')
        reader.get_by_role('slider', name='Position in the book').press('Tab')
        page.wait_for_timeout(100)
        assert 20 <= int(percent.inner_text()[:-1]) <= 25, percent.inner_text()
        assert left() == int(left())

        # The scrolling layout keeps the place and moves on at the end of a chapter.
        page.keyboard.press('ArrowRight')
        words = first()
        reader.get_by_role('button', name='Reading options').click()
        reader.get_by_role('button', name='Scrolling', exact=True).click()
        assert words[:20] in page.evaluate(VISIBLE)
        reader.get_by_role('button', name='Reading options').click()
        stage.focus()
        top = stage.evaluate('e => e.scrollTop')
        page.keyboard.press(' ')
        assert stage.evaluate('e => e.scrollTop') > top
        stage.evaluate('e => e.scrollTo(0, e.scrollHeight)')
        reader.get_by_role('button', name='Next chapter').click()
        chapter(page, 'Storm')
        page.keyboard.press('ArrowLeft')
        chapter(page, 'Evening')
        assert stage.evaluate('e => e.scrollTop + e.clientHeight >= e.scrollHeight - 2')
        reader.get_by_role('button', name='Reading options').click()
        reader.get_by_role('button', name='Pages', exact=True).click()

        # Another device reads on while this one still shows the book's details. Reading on here
        # opens the newer place, and what is read here then counts there.
        page.wait_for_timeout(100)
        page.keyboard.press('Escape')
        reader.wait_for(state='detached')
        other = page.context.browser.new_context(storage_state=page.context.storage_state(),
                                                 viewport=dict(width=390, height=844))
        try:
            phone = other.new_page()
            phone.set_default_timeout(12000)
            phone.route('**/api/v1/**', library.handle)
            # Signed in alike, but without this browser's own history.
            phone.add_init_script("for (const k of Object.keys(localStorage)) if (k.startsWith('hamster.playback')) localStorage.removeItem(k)")
            phone.goto(HOME + '?qa=epub-phone#/books/' + BOOK + '?read')
            reader_of(phone)
            before = library.marks[0]['place']
            phone.keyboard.press('ArrowLeft')
            phone.keyboard.press('ArrowLeft')
            saved(lambda marks: marks and marks[0]['place'] != before)
            phone.wait_for_timeout(400)
            there = phone.evaluate(VISIBLE)[:20]
            page.get_by_role('button', name=re.compile('^Continue ' + TITLE)).click()
            reader = reader_of(page)
            assert there in page.evaluate(VISIBLE), (there, page.evaluate(VISIBLE))
            page.keyboard.press('ArrowRight')
            page.wait_for_timeout(400)
            here = first()[:20]
            phone.keyboard.press('Escape')
            phone.get_by_role('button', name=re.compile('^Continue ' + TITLE)).click()
            reader_of(phone)
            assert here in phone.evaluate(VISIBLE), (here, phone.evaluate(VISIBLE))
        finally:
            other.close()

        # The dashboard shows how much has been read, beside the next episode of a show.
        library.next = [dict(id='00000000-0000-0000-0000-0000000000d1', itemId='00000000-0000-0000-0000-0000000000d2',
            kind='episode', section='tvshows', title='Low Tide', show='Skyline', seasonNumber=2, episodeNumber=5,
            subtitle='Skyline', at='2026-01-03T20:00:00Z', start=0, transcode=False, duration=2700, art=None)]
        page.wait_for_timeout(100)
        share = int(percent.inner_text()[:-1])
        assert share > 15, share
        page.keyboard.press('Escape')
        reader.wait_for(state='detached')
        saved(lambda marks: marks and marks[0]['start'] == share)
        page.goto(HOME + '?qa=epub-home#/tools/overview')
        resume = page.get_by_role('button', name=f'Resume {TITLE} at {share}%')
        resume.wait_for()
        cards = page.get_by_role('region', name='Continue playing').locator('.home-continue')
        assert cards.locator('strong').all_inner_texts() == [TITLE, 'Skyline']
        assert cards.first.locator('small').all_inner_texts() == ['Mara Lind', f'{share}% read']
        page.get_by_role('button', name='Play next episode Skyline S02E05 Low Tide').wait_for()
        assert resume.locator('progress').evaluate('e => [e.value, e.max]') == [share, 100]
        # A place too old for the dashboard still opens from the library, on any device.
        library.marks[0]['hidden'] = True
        page.evaluate("() => { for (const k of Object.keys(localStorage)) if (k.startsWith('hamster.playback')) localStorage.removeItem(k) }")
        page.goto(HOME + '?qa=epub-old#/tools/overview')
        page.get_by_role('button', name='Play next episode Skyline S02E05 Low Tide').wait_for()
        assert cards.locator('strong').all_inner_texts() == ['Skyline']
        page.goto(HOME + '?qa=epub-old-book#/books/' + BOOK)
        page.get_by_role('button', name=f'Continue {TITLE} at {share}%').wait_for()
        library.marks[0]['hidden'] = False
        page.goto(HOME + '?qa=epub-again#/tools/overview')
        resume.click()
        reader = reader_of(page)
        # The last page finishes the book.
        page.keyboard.press('End')
        chapter(page, 'Notes')
        assert percent.inner_text() == '100%'
        saved(lambda marks: not marks)
        page.keyboard.press('Home')
        chapter(page, 'Cover')

        # Right to left: the text, the page order and the sides all follow.
        page.goto('about:blank')
        page.unroute('**/api/v1/**', library.handle)
        library = EpubLibrary(('cover', 'one harbour'), {'one harbour': ARABIC}, language='ar', rtl=True,
                              contents=[dict(title='الميناء', chapter=1, depth=0)])
        page.route('**/api/v1/**', library.handle)
        page.set_viewport_size(dict(width=390, height=844))
        reader = open_book('epub-rtl')
        page.keyboard.press('ArrowLeft')
        chapter(page, 'الميناء')
        assert stage.locator('.reader-flow p').first.evaluate('e => getComputedStyle(e).direction') == 'rtl'
        opening = first()
        assert opening.startswith('الميناء'), opening
        tap(.1)
        assert stage.evaluate('e => e.scrollLeft') == -390, stage.evaluate('e => e.scrollLeft')
        assert page.evaluate(VISIBLE) and first() != opening
        swipe(120)
        assert left() == 2
        page.keyboard.press('ArrowRight')
        assert left() == 1
        page.keyboard.press('End')
        page.wait_for_timeout(100)
        assert page.evaluate(VISIBLE).strip()
        assert percent.inner_text() == '100%'

        # Paging back into a chapter and turning the phone keeps the page, and one file may come twice.
        page.goto('about:blank')
        page.unroute('**/api/v1/**', library.handle)
        library = EpubLibrary(('one harbour', 'notes', 'notes'))
        page.route('**/api/v1/**', library.handle)
        reader = open_book('epub-back')
        page.keyboard.press('End')
        chapter(page, 'Notes')
        page.wait_for_function("document.querySelector('.reader-percent').textContent === '100%'")
        for _ in range(2):
            page.keyboard.press('ArrowLeft')
            reader_of(page)
        chapter(page, 'Evening')
        page.keyboard.press('ArrowLeft')
        words = first()
        page.set_viewport_size(dict(width=844, height=390))
        page.wait_for_timeout(200)
        assert words[:20] in page.evaluate(VISIBLE), (words, page.evaluate(VISIBLE))

        # A last chapter that fits a large window but not a small one is only finished in the first.
        page.goto('about:blank')
        page.unroute('**/api/v1/**', library.handle)
        library = EpubLibrary(('notes', 'one harbour'))
        page.route('**/api/v1/**', library.handle)
        page.set_viewport_size(dict(width=2400, height=3000))
        reader = open_book('epub-end')
        page.keyboard.press('ArrowRight')
        page.wait_for_function("document.querySelector('.reader-percent').textContent === '100%'")
        page.wait_for_timeout(500)
        assert library.saves and not library.marks
        page.set_viewport_size(dict(width=390, height=844))
        saved(lambda marks: marks and marks[0]['place'] == '1:0')

        # Files that cannot be opened say why and offer the original.
        for error in ('This book is copy-protected (DRM), so Hamster cannot open it.',
                      'This EPUB file is damaged or incomplete and cannot be opened.'):
            library.error = error
            page.goto('about:blank')
            page.goto(HOME + '?qa=epub-error#/books/' + BOOK + '?read')
            reader = page.locator('dialog.reader')
            reader.get_by_role('alert').get_by_text(error).wait_for()
            assert reader.get_by_role('link', name='Download').get_attribute('href') == DOWNLOAD
            assert not reader.get_by_role('button', name='Retry').count()
    finally:
        page.unroute('**/api/v1/**', library.handle)
        page.set_viewport_size(original)
