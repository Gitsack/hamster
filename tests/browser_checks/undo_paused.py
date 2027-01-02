EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/imports/folders/c1/undo', 409)] * 3

def check_undo_paused(page):
    """A paused addition asks before it takes back what was already added: what goes, which titles stay and which
    requests open again. Looking and leaving change nothing. With nothing added yet, one click cancels it. If someone
    else continued the addition meanwhile, the new summary is shown and needs a confirmation of its own."""
    kept = dict(section='movies', id='x', title='Brass Weather', year=2009, files=1, reasons=['used', 'requested'])
    progress, preview, phase, polls, sent, looked = {}, {}, ['adding'], [0], [], []
    stale = 'The addition or its titles changed in the meantime, so nothing was undone.'
    meanwhile, old = [], []

    def start(added, **more):
        progress.update(files=6, titles=5, lookedUp=5, queued=6 - added, done=added, added=added, failed=0)
        preview.clear()
        preview.update(dict(remove=0, restore=0, files=0, wanted=0, stays=[], waiting=6 - added, paused=True, running=False,
                            revision='first'), **more)
        phase[0] = 'adding'
        meanwhile.clear()
        sent.clear()
        looked.clear()

    def mock(route):
        path, method = route.request.url.split('/api/v1/')[1], route.request.method
        if method != 'GET':
            sent.append((method, path) + ((route.request.post_data_json.get('revision'),) if path.endswith('/undo') else ()))
        if path == 'capabilities':
            data = dict(writable=True, jobs=True, media=['movies', 'tv'])
        elif path == 'imports/folders' and method == 'GET':
            data = dict(roots=[dict(id='r', name='Old collection', path='/media/old', media='movies')], checks=[], lookup=True)
        elif path == 'imports/folders':
            data = dict(id='c1')
        elif path == 'imports/folders/c1':
            if phase[0] == 'undoing' and not old:
                polls[0] += 1
                phase[0] = 'added' if polls[0] > 1 else 'undoing'
            paused = phase[0] == 'adding'
            data = dict(id='c1', root='Old collection', path='/media/old', phase=phase[0], registered=0, skipped=0, partial=False,
                        error='The library storage is not responding.' if paused else None, interrupted=paused or bool(old), offline=paused,
                        unconfirmed=bool(old),
                        undoneAt=None if paused else '2026-01-01T00:00:00Z', progress=progress, titles=[], files=[], revision='1',
                        lookup=True, unproven=False, totals=dict(files=0, selected=0, movies=0, episodes=0, newMovies=0, newShows=0,
                                                               filled=0, requested=0, downloading=0, upgrades=0, open=0))
        elif path == 'imports/folders/c1/continue' and old:
            old.clear()
            phase[0], data = 'added', dict(id='c1')
        elif path == 'imports/folders/c1/undo' and method == 'GET':
            looked.append(path)
            data = preview
        elif path == 'imports/folders/c1/undo' and meanwhile:
            meanwhile.pop()()
            return route.fulfill(status=409, json=dict(error=stale))
        elif path == 'imports/folders/c1/undo':
            phase[0], polls[0], data = 'undoing', 0, dict(id='c1')
        else:
            return route.fallback()
        route.fulfill(json=data)

    def paused(name, heading='Paused'):
        page.goto(f'http://127.0.0.1:43337/?qa=undo-paused-{name}#/tools/imports/library')
        page.get_by_role('button', name='Add a folder', exact=True).click()
        page.get_by_role('button', name='Check folder').click()
        page.get_by_role('heading', name=heading + ': Old collection').wait_for()
        sent.clear()

    undo = lambda revision: ('POST', 'imports/folders/c1/undo', revision)
    ask = page.get_by_role('button', name='Undo what was added')
    dialog = page.get_by_role('dialog', name='Undo this addition?')
    page.route('**/api/v1/**', mock)
    try:
        start(4, remove=1, restore=2, files=3, wanted=2, stays=[kept])
        paused('partial')
        # Three ways out, and none of them sends anything.
        for leave in (lambda: page.keyboard.press('Escape'),
                      lambda: dialog.get_by_role('button', name='Close').click(),
                      lambda: dialog.get_by_role('button', name='Keep everything').click()):
            ask.click()
            dialog.get_by_text('2 earlier requests will be open again, so Hamster may download them automatically.').wait_for()
            dialog.get_by_text('Brass Weather (2009)').wait_for()
            dialog.get_by_text('1 file · someone played, watched or saved it, requested').wait_for()
            dialog.get_by_text('2 files that are not added yet are left out.').wait_for()
            leave()
            dialog.wait_for(state='detached')
            assert ask.evaluate('el => el === document.activeElement')
        page.wait_for_load_state('networkidle')
        assert not sent and len(looked) == 3, (sent, looked)
        page.get_by_role('heading', name='Paused: Old collection').wait_for()
        ask.click()
        confirm = dialog.get_by_role('button', name='Undo 3 files')
        confirm.wait_for()
        for width, scheme in ((320, 'dark'), (390, 'light'), (1280, 'dark')):
            page.set_viewport_size(dict(width=width, height=844))
            page.emulate_media(color_scheme=scheme)
            assert page.evaluate('document.body.scrollWidth <= innerWidth'), width
            assert dialog.evaluate('el => el.scrollWidth <= el.clientWidth + 1'), width
        confirm.dblclick()
        dialog.wait_for(state='detached')
        page.get_by_role('button', name='Check folder again').wait_for()
        page.wait_for_load_state('networkidle')
        assert sent == [undo('first')], sent

        # Every added title was used since. The rest of the addition can still be called off.
        start(1, stays=[kept])
        paused('kept')
        ask.click()
        dialog.get_by_text('Brass Weather (2009)').wait_for()
        assert not dialog.get_by_text('open again').count()
        dialog.get_by_role('button', name='Stop this addition').click()
        page.get_by_role('button', name='Check folder again').wait_for()
        assert sent == [undo('first')], sent

        # Nothing was added, so there is nothing to ask.
        start(0)
        paused('empty')
        page.get_by_role('button', name='Cancel this addition').click()
        page.get_by_role('button', name='Check folder again').wait_for()
        page.wait_for_load_state('networkidle')
        assert sent == [undo(None)] and not looked, (sent, looked)

        # Someone else let it finish. The dialog stays, says so, and shows what an undo means now.
        def finished():
            phase[0] = 'added'
            preview.update(files=6, restore=5, wanted=4, waiting=0, paused=False, revision='second')
        start(4, remove=1, restore=2, files=3, wanted=1)
        paused('stale')
        meanwhile.append(finished)
        ask.click()
        dialog.get_by_role('button', name='Undo 3 files').dblclick()
        dialog.get_by_role('alert').get_by_text(stale).wait_for()
        dialog.get_by_text('4 earlier requests will be open again').wait_for()
        again = dialog.get_by_role('button', name='Undo 6 files')
        again.wait_for()
        assert not dialog.get_by_text('not added yet').count()
        page.wait_for_load_state('networkidle')
        assert sent == [undo('first')], sent
        for width, scheme in ((320, 'dark'), (390, 'light'), (1280, 'dark')):
            page.set_viewport_size(dict(width=width, height=844))
            page.emulate_media(color_scheme=scheme)
            assert dialog.evaluate('el => el.scrollWidth <= el.clientWidth + 1'), width
        again.click()
        dialog.wait_for(state='detached')
        assert sent == [undo('first'), undo('second')], sent

        # While files are being added there is nothing to confirm. The summary comes by itself.
        def going_on():
            preview.update(running=True, revision='second')
        start(1, stays=[kept])
        paused('running')
        meanwhile.append(going_on)
        ask.click()
        dialog.get_by_role('button', name='Stop this addition').click()
        dialog.get_by_text('Someone continued this addition.').wait_for()
        assert dialog.locator('footer .primary').is_disabled()
        finished()
        preview.update(running=False, revision='third')
        dialog.get_by_role('button', name='Undo 6 files').wait_for()
        assert sent == [undo('first')], sent
        dialog.get_by_role('button', name='Keep everything').click()
        dialog.wait_for(state='detached')
        page.get_by_role('button', name='Check folder again').wait_for()

        # Cancelling an addition that is no longer empty opens the summary instead.
        start(0)
        paused('filled')
        meanwhile.append(finished)
        page.get_by_role('button', name='Cancel this addition').click()
        dialog.get_by_role('alert').get_by_text(stale).wait_for()
        dialog.get_by_role('button', name='Undo 6 files').click()
        dialog.wait_for(state='detached')
        assert sent == [undo(None), undo('second')], sent

        # An undo from an older build, without a saved confirmation, does not simply go on.
        for leave in (True, False):
            start(4, remove=1, files=1, stays=[kept], waiting=0, paused=False)
            phase[0] = 'undoing'
            old.append(True)
            paused('older-kept' if leave else 'older-undone', 'Interrupted')
            page.get_by_text('did not save what was confirmed').wait_for()
            assert not page.get_by_role('button', name='Continue', exact=True).count()
            for width, scheme in ((320, 'dark'), (1280, 'light')):
                page.set_viewport_size(dict(width=width, height=844))
                page.emulate_media(color_scheme=scheme)
                assert page.evaluate('document.body.scrollWidth <= innerWidth'), width
            page.get_by_role('button', name='Review what is left').click()
            dialog.get_by_text('Brass Weather (2009)').wait_for()
            asked = [('POST', 'imports/folders/c1/continue')]
            assert sent == asked, sent
            dialog.get_by_role('button', name='Keep everything' if leave else 'Undo 1 file').click()
            dialog.wait_for(state='detached')
            page.get_by_role('button', name='Check folder again').wait_for()
            assert sent == (asked if leave else asked + [undo('first')]), sent
    finally:
        page.unroute('**/api/v1/**', mock)
