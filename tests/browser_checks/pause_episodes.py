BASE = 'http://127.0.0.1:43337/'


def check_pause_episodes(page):
    """Before, right after and on a later visit, a pause names its episode and spares the others."""
    at = '2026-03-15T13:00:00Z'
    rest = 'Other and future episodes are not affected.'
    paused = []

    def failure(item, media, **more):
        state = dict(paused=True, at=at, by='Sam', running=None) if item in paused else dict(paused=False)
        return dict(id='row-' + item, title=item + '.1080p.WEB', status='failed', severity='error', media=media, retries=state,
                    downloadClient='Basement', errorMessage='Repair failed, not enough repair blocks', completedAt=at) | more

    def rows():
        show = lambda n: dict(tvShowId='show', tvShowTitle='Silver Coast', seasonNumber=1, episodeNumber=n, episodeTitle=f'Tide {n}')
        return [failure('e1', show(1), episodeId='e1'), failure('e2', show(2), episodeId='e2'),
                failure('harbor', dict(movieId='harbor', movieTitle='Harbor Lights'))]

    def history(route):
        data = rows() if 'status=failed' in route.request.url else []
        route.fulfill(json=dict(data=data, meta=dict(lastPage=1, currentPage=1, total=len(data))))

    def pause(route):
        paused.append(route.request.url.rsplit('/', 1)[1])
        route.fulfill(json=dict(paused=True, sending=False, running=None))

    page.route('**/api/v1/capabilities', lambda r: r.fulfill(json=dict(r.fetch().json(), writable=True, jobs=True)))
    counts = dict(active=0, importing=0, failed=3, failedRoutine=0, archived=0, stuckImporting=0, unmatchedPending=0,
                  unreachable=[], stalled=0)
    page.route('**/api/v1/activity/counts', lambda r: r.fulfill(json=counts))
    page.route('**/api/v1/queue', lambda r: r.fulfill(json=[]))
    page.route('**/api/v1/queue/history*', history)
    page.route('**/api/v1/automation/pauses/*', pause)
    row = lambda name: page.locator('.activity-transfer').filter(has_text=name)
    button = lambda name: page.get_by_role('button', name=name, exact=True)

    def visit(stage):
        """Each visit starts without the confirmation of the last action."""
        for scheme, width in (('light', 1280), ('dark', 390), ('light', 320)):
            page.emulate_media(color_scheme=scheme)
            page.set_viewport_size(dict(width=width, height=844))
            page.goto(f'{BASE}?qa=episodes-{stage}-{width}#/tools/activity')
            row('Harbor Lights').wait_for()
            for n in (1, 2):
                code, name = f'S01E0{n}', f'Silver Coast · S01E0{n} · Tide {n}'
                text = row(name).get_by_text(rest)
                assert text.count() == 1 and text.is_visible(), (stage, width, code)
                if f'e{n}' in paused:
                    # The pause outlasts a release sent by hand, and does not prevent one.
                    notice = row(name).locator('.activity-retries p').inner_text()
                    assert notice.startswith('Automatic retries stay paused until you resume. You can still choose a release. '
                                             f'Paused for {code} by Sam, '), (stage, width, notice)
                    assert row(name).get_by_text('Choose a release', exact=True).is_enabled()
                    assert button('Resume retries · ' + name).count() == 1
                    assert not button('Pause retries · ' + name).count()
                    continue
                # Heard with the button, and close enough to it to be read with it.
                control = button('Pause retries · ' + name)
                assert control.evaluate('e => document.getElementById(e.getAttribute("aria-describedby")).textContent') == rest
                box, note = control.bounding_box(), text.bounding_box()
                gap = note['x'] - box['x'] - box['width'] if width == 1280 else note['y'] - box['y'] - box['height']
                assert 0 <= gap <= 12, (stage, width, box, note)
            # A movie has no episodes to speak of.
            assert 'episode' not in row('Harbor Lights').inner_text()
            assert button('Pause retries · Harbor Lights').get_attribute('aria-describedby') is None
            assert page.evaluate('document.documentElement.scrollWidth <= innerWidth'), (stage, width)

    visit('none')
    for n in (1, 2):
        button(f'Pause retries · Silver Coast · S01E0{n} · Tide {n}').click()
        said = f'Automatic retries paused for Silver Coast · S01E0{n} · Tide {n}. {rest}'
        page.get_by_role('status').get_by_text(said, exact=True).wait_for()
        visit(f'paused-{n}')
    assert paused == ['e1', 'e2'], paused
    page.emulate_media(color_scheme=None)
