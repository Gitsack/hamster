"""A place cleared on one device while the same book stays open on another."""
from browser_helpers import check_width
from epub_helpers import BOOK, TITLE, EpubLibrary, reader_of

HOME = 'http://127.0.0.1:43337/'

def check_epub_two_devices(page):
    failed = []
    def expect(name, ok, seen=None):
        if not ok: failed.append((name, seen))
    browser, state = page.context.browser, page.context.storage_state()

    def device(library, viewport=(390, 844)):
        """The book open on a second device. `net` holds, drops or passes on what it saves."""
        context = browser.new_context(storage_state=state, viewport=dict(width=viewport[0], height=viewport[1]))
        tab = context.new_page()
        tab.set_default_timeout(12000)
        net = dict(mode='up', held=[])
        def handle(route):
            if route.request.method == 'PUT' and net['mode'] != 'up':
                return route.abort() if net['mode'] == 'down' else net['held'].append(route)
            library.handle(route)
        tab.route('**/api/v1/**', handle)
        tab.goto(HOME + '?qa=two#/books/' + BOOK + '?read')
        reader_of(tab)
        return context, tab, net
    def turn(tab, key='ArrowRight'):
        tab.keyboard.press(key)
        reader_of(tab)
    def until(tab, check):
        for _ in range(60):
            if check(): return True
            tab.wait_for_timeout(50)
        return False
    def reading(library=None):
        """A device that has read some pages, all of them saved."""
        library = library or EpubLibrary()
        context, tab, net = device(library)
        turn(tab)
        turn(tab)
        assert until(tab, lambda: library.marks), 'Nothing saved'
        tab.wait_for_timeout(350)
        return library, context, tab, net
    def genuine(name, library, tab):
        """Reading on after the clearing counts, at the page now shown."""
        saves = library.marks and library.marks[0]['place']
        turn(tab)
        ok = until(tab, lambda: library.marks and library.marks[0]['place'] != saves)
        expect(name + ': reading on is saved', ok, library.marks)

    # Cleared in the details on this device. An open book that is left alone, resized and closed keeps quiet.
    library, context, tab, net = reading()
    page.route('**/api/v1/**', library.handle)
    page.route('**/api/v1/me/library/**', lambda route: route.fulfill(
        json=dict(saved=False, requested=False, mediaType='book', externalId=BOOK)))
    page.goto(HOME + '?qa=two-clear#/books/' + BOOK)
    page.once('dialog', lambda dialog: dialog.accept())
    page.locator('dialog[open]').get_by_role('button', name='More actions').click()
    page.get_by_role('button', name='Clear reading position').click()
    page.get_by_role('button', name='Read ' + TITLE, exact=True).wait_for()
    assert not library.marks and library.cleared
    for size in ((844, 390), (1280, 845), (390, 844)):
        tab.set_viewport_size(dict(width=size[0], height=size[1]))
        tab.wait_for_timeout(400)
    expect('left open', not library.marks, library.marks)
    genuine('left open', library, tab)
    # What was read since then opens here too.
    page.reload()
    page.get_by_role('button', name='Continue ' + TITLE).wait_for()
    library.clear()
    tab.keyboard.press('Escape')
    tab.locator('dialog.reader').wait_for(state='detached')
    tab.wait_for_timeout(400)
    expect('book closed', not library.marks, library.marks)
    context.close()
    page.unroute('**/api/v1/**')

    # A tab closed after the clearing.
    library, context, tab, net = reading()
    library.clear()
    tab.goto('about:blank')
    tab.wait_for_timeout(300)
    expect('tab closed', not library.marks, library.marks)
    context.close()

    # A page turned just before the clearing, whose save was still waiting.
    library, context, tab, net = reading()
    tab.keyboard.press('ArrowRight')
    library.clear()
    tab.wait_for_timeout(700)
    expect('delayed autosave', not library.marks, library.marks)
    genuine('delayed autosave', library, tab)
    context.close()

    # A save stuck on its way, and another waiting behind it.
    library, context, tab, net = reading()
    net['mode'] = 'hold'
    turn(tab)
    assert until(tab, lambda: net['held'])
    turn(tab)
    tab.wait_for_timeout(400)
    library.clear()
    net['mode'] = 'up'
    library.handle(net['held'].pop())
    tab.wait_for_timeout(500)
    expect('stuck and queued saves', not library.marks, library.marks)
    genuine('stuck and queued saves', library, tab)
    context.close()

    # The same, but the reader turned the last page after the clearing: only that one counts.
    library, context, tab, net = reading()
    net['mode'] = 'hold'
    turn(tab)
    assert until(tab, lambda: net['held'])
    library.clear()
    tab.wait_for_timeout(50)
    turn(tab)
    tab.wait_for_timeout(400)
    net['mode'] = 'up'
    stale = net['held'][0].request.post_data_json['place']
    library.handle(net['held'].pop())
    ok = until(tab, lambda: library.marks and library.marks[0]['place'] != stale)
    expect('turned while stuck', ok, (stale, library.marks))
    context.close()

    # Offline when the place was cleared. Coming back restores nothing by itself.
    library, context, tab, net = reading()
    net['mode'] = 'down'
    turn(tab)
    tab.wait_for_timeout(400)
    library.clear()
    net['mode'] = 'up'
    tab.evaluate("() => { dispatchEvent(new Event('online')); document.dispatchEvent(new Event('visibilitychange')) }")
    tab.wait_for_timeout(500)
    expect('reconnected', not library.marks, library.marks)
    genuine('reconnected', library, tab)
    context.close()

    # Read offline after the place was cleared elsewhere: the next page sends it all.
    library, context, tab, net = reading()
    library.clear()
    net['mode'] = 'down'
    turn(tab)
    tab.wait_for_timeout(400)
    net['mode'] = 'up'
    genuine('read offline since', library, tab)
    context.close()

    # Cleared on the very device whose first save is still stuck.
    library = EpubLibrary()
    context, tab, net = device(library)
    net['mode'] = 'hold'
    turn(tab)
    assert until(tab, lambda: net['held'])
    net['mode'] = 'up'
    tab.keyboard.press('Escape')
    tab.get_by_role('button', name='Continue ' + TITLE).wait_for()
    tab.once('dialog', lambda dialog: dialog.accept())
    tab.locator('dialog[open]').get_by_role('button', name='More actions').click()
    tab.get_by_role('button', name='Clear reading position').click()
    tab.get_by_role('button', name='Read ' + TITLE, exact=True).wait_for()
    library.handle(net['held'].pop())
    tab.wait_for_timeout(500)
    expect('first save stuck', not library.marks, library.marks)
    assert tab.get_by_role('button', name='Read ' + TITLE, exact=True).is_visible()
    tab.get_by_role('button', name='Read ' + TITLE, exact=True).click()
    reader_of(tab)
    genuine('first save stuck', library, tab)
    context.close()

    # A page that waited, as in a sleeping laptop, is sent for as long as clearings are remembered.
    for days in (29, 31):
        library, context, tab, net = reading()
        net['mode'] = 'hold'
        turn(tab)
        assert until(tab, lambda: net['held'])
        before = library.marks[0]['place']
        turn(tab)
        tab.wait_for_timeout(400)
        tab.evaluate('days => { const now = Date.now.bind(Date); Date.now = () => now() + days * 864e5 }', days)
        net['mode'] = 'up'
        net['held'].pop().abort()
        tab.wait_for_timeout(500)
        sent = library.marks[0]['place'] != before
        expect(f'{days} days asleep', sent == (days < 30), library.marks)
        # Either way it is still known here, and what the server had is untouched.
        local = tab.evaluate("Object.entries(localStorage).find(([k]) => k.startsWith('hamster.playback'))[1]")
        expect(f'{days} days asleep: kept here', '"place":"1:' in local and before not in local, local)
        genuine(f'{days} days asleep', library, tab)
        context.close()

    # On the last chapter a window that shows its end, and then does not, saves without a page turn.
    library = EpubLibrary(('notes', 'one harbour'))
    context, tab, net = device(library)
    turn(tab)
    assert until(tab, lambda: library.marks), 'Nothing saved'
    library.clear()
    for size in ((2400, 3000), (390, 844)):
        tab.set_viewport_size(dict(width=size[0], height=size[1]))
        tab.wait_for_timeout(600)
    expect('resized at the end', not library.marks, library.marks)
    genuine('resized at the end', library, tab)
    check_width(tab)
    context.close()
    assert not failed, '\n'.join(map(str, failed))
