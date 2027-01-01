from urllib.parse import urlparse

from browser_helpers import wait_shown

# The gone and failed titles deliberately answer 404 and 503.
EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/movies/' + id, status) for id, status in (
    ('00000000-0000-0000-0000-00000000dead', 404), ('00000000-0000-0000-0000-0000000000c2', 503))]

def check_consistency(page):
    """Shared shell behaviour: unknown routes, the skip link, one page width and one set of words."""
    base='http://127.0.0.1:43337/'
    original=page.viewport_size
    gone='00000000-0000-0000-0000-00000000dead'
    row=dict(genres=[],year=2024,addedAt='2024-05-06T12:00:00Z',monitored=True)
    films=[dict(row,id='00000000-0000-0000-0000-0000000000c1',title='Owned Film',hasFile=True,requested=False),
           dict(row,id='00000000-0000-0000-0000-0000000000c2',title='Wanted Film',hasFile=False,requested=False)]
    def mock(route):
        path=urlparse(route.request.url).path.removeprefix('/api/v1/')
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['movies','tv','music','books']))
        if path=='movies':
            return route.fulfill(json=films)
        if path.startswith('me/library/'):
            return route.fulfill(json=dict(mediaType='movie',externalId='1',saved=False,requested=False))
        if path=='movies/'+gone:
            return route.fulfill(status=404,json=dict(error='Movie not found'))
        if path=='movies/'+films[1]['id'] and mode['down']:
            return route.fulfill(status=503,json=dict(error='Failed to load movies'))
        for film in films:
            if path=='movies/'+film['id']:
                return route.fulfill(json=dict(film,releaseDate='2021-03-02',status='released'))
        return route.fallback()
    mode=dict(down=False)
    page.route('**/api/v1/**',mock)
    # A new document, so the app asks for its capabilities again.
    page.goto(base+'?qa=consistency')
    try:
        page.set_viewport_size(dict(width=1440,height=900))
        # A wrong address says so instead of quietly showing Movies.
        for route in ('nope','tools/nope','movies/not-an-id','nope/'+films[0]['id']):
            page.goto(base+'#/'+route)
            page.get_by_role('heading',name='Page not found').wait_for()
            assert not page.locator('.movie, dialog[open]').count(),route
            assert not page.locator('.desktop-sidebar nav [aria-current]').count(),route
        page.set_viewport_size(dict(width=390,height=844))
        page.locator('.tab-bar').wait_for()
        assert not page.locator('.tab-bar :is([aria-current],[data-active=true])').count()
        page.set_viewport_size(dict(width=1440,height=900))
        page.get_by_role('link',name='Go to dashboard').click()
        page.locator('.home').wait_for()

        # The first tab stop skips the sidebar and header, and leaves the route alone.
        page.goto(base+'?qa=skip#/movies')
        page.locator('.movie').first.wait_for()
        skip=page.get_by_role('link',name='Skip to content')
        assert skip.evaluate('el=>el.getBoundingClientRect().bottom<=0')
        page.keyboard.press('Tab')
        assert skip.evaluate('el=>el===document.activeElement && el.getBoundingClientRect().top>=0')
        page.keyboard.press('Enter')
        assert page.evaluate("document.activeElement.tagName")=='MAIN'
        assert page.url.endswith('#/movies'),page.url
        page.keyboard.press('Tab')
        assert page.evaluate("document.activeElement.closest('main')!==null")

        # A tile without artwork prints its title once, in the caption.
        assert page.locator('.movie').first.inner_text().count('Owned Film')==1

        # Browse screens share one left edge, and settings screens another.
        def left(route,selector):
            page.goto(base+'#/'+route)
            wait_shown(page.locator(selector).first)
            return round(page.locator(selector).first.bounding_box()['x'])
        page.set_viewport_size(dict(width=1920,height=1000))
        browse={left(*at) for at in (('movies','.library-collection'),('tools/discover','.discover'),
                                     ('tools/discover/books','.discover'),
                                     ('tools/overview','.home'),('tools/watchlist','.watchlist'))}
        assert len(browse)==1,browse
        forms={left(*at) for at in (('tools/settings','.settings-overview'),('tools/account','.account-panel'),
                                    ('tools/naming','.naming'),('tools/lists','.import-lists'),
                                    ('tools/versions','.versions-view'),('tools/playback','.playback-settings'))}
        assert len(forms)==1,forms
        page.set_viewport_size(dict(width=1440,height=900))

        # A title on disk has nothing to request. A missing one does.
        request=page.locator('.item-tools').get_by_role('button',name='Request for library')
        for film,offered in zip(films,(0,1)):
            page.goto(base+'#/movies/'+film['id'])
            page.locator('dialog h3').get_by_text(film['title'],exact=True).wait_for()
            facts=page.locator('.library-facts')
            facts.get_by_text('Following',exact=True).wait_for()
            assert not facts.get_by_text('Monitored').count()
            assert 'Released' in facts.inner_text() and '2021-03-02' not in facts.inner_text()
            page.get_by_role('button',name='More actions').click()
            page.locator('.item-tools').get_by_role('button',name='Unfollow').wait_for()
            assert request.count()==offered,film['title']
            page.keyboard.press('Escape')
            page.keyboard.press('Escape')
            page.locator('.sheet-body').wait_for(state='detached')

        # A title that is gone leads back. A failed load can be tried again.
        # Each opens from a loaded library, because loading one asks for the title again.
        def open_title(query,id):
            page.goto(base+'?qa='+query+'#/movies')
            page.locator('.movie').first.wait_for()
            page.wait_for_load_state('networkidle')
            page.evaluate('id=>{location.hash="/movies/"+id}',id)
        open_title('gone',gone)
        alert=page.locator('dialog [role=alert]')
        alert.get_by_text('Movie not found').wait_for()
        assert page.locator('dialog[open]').bounding_box()['width']==720
        assert not alert.get_by_role('button',name='Retry').count()
        alert.get_by_role('button',name='Back to library').click()
        page.locator('.sheet-body').wait_for(state='detached')
        assert page.url.endswith('#/movies'),page.url
        mode['down']=True
        page.route('**/api/v1/movies',lambda r:r.fulfill(json=films[:1]))
        open_title('down',films[1]['id'])
        alert.get_by_role('button',name='Retry').wait_for()
        assert not alert.get_by_role('button',name='Back to library').count()
        mode['down']=False
        alert.get_by_role('button',name='Retry').click()
        page.locator('dialog h3').get_by_text('Wanted Film',exact=True).wait_for()
    finally:
        page.unroute('**/api/v1/movies')
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)
        page.goto(base+'#/movies')
        page.locator('.sheet-body').wait_for(state='detached')
        page.locator('.movie').first.wait_for()
