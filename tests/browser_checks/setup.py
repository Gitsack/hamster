def check_setup(page):
    base = 'http://127.0.0.1:43337/'
    start = page.url
    counts = dict(folders=0, profiles=0, formats=0, lists=0, indexers=0, prowlarr=False, clients=0,
                  users=1, admins=1, targets=0, failedHooks=0, failedNotifications=0)
    state = dict(enabledMediaTypes=['movies', 'tv'], hasTmdbApiKey=False, counts=counts)
    page.route('**/api/v1/settings/overview', lambda r: r.fulfill(json=state))
    card = page.locator('.setup-checklist')
    forget = "Object.keys(localStorage).filter(k=>k.startsWith('setup.checklist.')).forEach(k=>localStorage.removeItem(k))"
    def dashboard():
        page.goto(base + '#/tools/account')
        with page.expect_response('**/api/v1/settings/overview'):
            page.goto(base + '#/')
        page.get_by_label('Library overview').wait_for()

    # A configured install never shows the checklist.
    complete = dict(counts, folders=2, profiles=1, indexers=1, clients=1)
    state.update(hasTmdbApiKey=True, counts=complete)
    page.evaluate(forget)
    dashboard()
    page.get_by_role('heading', name='Library', exact=True).wait_for()
    assert not card.count()

    # A fresh install lists every missing step with a link to the setting that fixes it.
    state.update(hasTmdbApiKey=False, counts=counts)
    dashboard()
    card.get_by_role('heading', name='Finish setup').wait_for()
    card.get_by_text('0 of 5 done').wait_for()
    links = card.locator('li a').evaluate_all('links => links.map(a => a.getAttribute("href"))')
    assert links == ['#/tools/media', '#/tools/media', '#/tools/quality', '#/tools/indexers',
                     '#/tools/download-clients', '#/tools/users'], links
    assert not page.get_by_text('No download client enabled').count()
    assert not card.get_by_role('button', name='Dismiss').count()
    assert page.evaluate('document.body.scrollWidth <= window.innerWidth')

    # Steps tick off as soon as the dashboard is shown again.
    state['counts'] = dict(counts, folders=1)
    card.get_by_role('link', name='Add a library folder').click()
    page.wait_for_function("location.hash === '#/tools/media'")
    card.wait_for(state='detached')
    page.go_back()
    card.get_by_text('1 of 5 done').wait_for()
    assert card.locator('li[data-done=true]').all_inner_texts()[0].startswith('Add a library folder')

    # Finishing keeps a confirmation until the operator dismisses it.
    state.update(hasTmdbApiKey=True, counts=complete)
    dashboard()
    card.get_by_role('heading', name='Setup complete').wait_for()
    card.get_by_role('button', name='Dismiss').click()
    card.wait_for(state='detached')
    dashboard()
    page.get_by_role('heading', name='Library', exact=True).wait_for()
    assert not card.count()
    page.unroute('**/api/v1/settings/overview')

    # Empty screens explain themselves and offer one next step.
    page.route('**/api/v1/me/requests', lambda r: r.fulfill(json={'items': []}))
    page.goto(base + '#/requests')
    page.get_by_role('heading', name='No requests yet').wait_for()
    action = page.locator('.watch-blank a.empty-action')
    assert action.inner_text() == 'Find something to request'
    assert action.get_attribute('href') == '#/tools/discover'
    page.unroute('**/api/v1/me/requests')
    page.route('**/api/v1/calendar?*', lambda r: r.fulfill(json=[]))
    page.goto(base + '#/tools/calendar')
    page.get_by_text('Release dates for titles in your library appear here.').wait_for()
    assert page.locator('.calendar-empty a.empty-action').inner_text() == 'Find something to add'
    page.unroute('**/api/v1/calendar?*')
    page.evaluate(forget)
    page.goto(start)
    page.locator('.movie').first.wait_for()
