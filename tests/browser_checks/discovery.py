from browser_helpers import check_width

# The stale-save scenario deliberately returns exactly one conflict.
EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/watchlist/movie/414', 409)]

def check_discovery(page):
    page.set_viewport_size({'width':390,'height':844})
    from urllib.parse import parse_qs, urlsplit

    requests=[]
    def record(req):
        if any(path in req.url for path in ('/qualityprofiles','/rootfolders','/indexers/search','/queue/grab')):
            requests.append(req.url)
    page.on('request',record)
    page.route('**/api/v1/capabilities',lambda r:r.fulfill(json={
        'writable':True,'jobs':False,'media':['movies','tv']}))
    page.route('**/api/v1/for-you',lambda r:r.fulfill(json={'cards':[
        dict(mediaType='movie',externalId='414',title='Winter Song',year=2020)]}))
    page.route('**/api/v1/for-you/extras/movie/*',lambda r:r.fulfill(json={
        'key':'fixture1','runtime':109,'genres':['Drama'],'cast':[dict(id=100+i,name=f'Actor {i}') for i in range(8)],
        'collection':dict(id=12,name='Test collection')}))
    page.route('**/api/v1/for-you/extras/movie/707',lambda r:r.fulfill(json={
        'key':None,'cast':[],'overview':'A familiar face.'}))
    page.route('**/api/v1/watch-providers/links?*',lambda r:r.fulfill(json={'links':[]}))
    page.route('**/api/v1/watch-providers/batch',lambda r:r.fulfill(json={'providers':{}}))
    page.route('**/api/v1/discovery/search?*',lambda r:r.fulfill(json=[
        dict(title='Long Way Home',year=2024,providerId='154',overview='A trip across the ocean.')]))
    writes=[]
    def save(route):
        writes.append((route.request.method, route.request.post_data_json['title']))
        if route.request.url.endswith('/414'):
            route.fulfill(status=409,json={'error':'Already requested.'})
        else:
            route.fulfill(status=204)
    page.route('**/api/v1/watchlist/movie/*',save)
    titles={}
    def discover(route):
        url=urlsplit(route.request.url)
        params=parse_qs(url.query)
        category=params['category'][0]
        number=int(params['page'][0])
        media='Show' if '/tvshows/' in url.path else 'Movie'
        if category=='genre':
            category=f"{params['genreId'][0]} {params['sortBy'][0]}"
        title=f'{media} {category} {number}'
        tmdb_id=titles.setdefault(title,500+len(titles))
        results=[dict(tmdbId=tmdb_id,title=title,year=2025)]
        if category=='popular' and number==1:
            results.append(dict(tmdbId=707,title='Already here',libraryId='local'))
        route.fulfill(json=dict(page=number,totalPages=2 if category=='popular' else 1,
                                results=results))
    page.route('**/api/v1/movies/discover?*',discover)
    page.route('**/api/v1/tvshows/discover?*',discover)
    page.route('**/api/v1/recommendations/*',lambda r:r.fulfill(json={'lanes':[]}))
    page.goto('http://127.0.0.1:43337/search')
    for category in ('popular','now_playing','trending','top_rated','recommendations'):
        page.get_by_role('button',name=f'Movie {category} 1 · 2025',exact=True).wait_for()
    page.route('**/api/v1/explore/collection/movie/12',lambda r:r.fulfill(json={
        'name':'Test collection','results':[dict(tmdbId=120,title='On disk',hasFile=True),
                                            dict(tmdbId=121,title='Missing sequel',hasFile=False)]}))
    page.route('**/api/v1/explore/person/movie/100',lambda r:r.fulfill(json={
        'name':'Actor 0','results':[dict(tmdbId=122,title='Another film')]}))
    page.get_by_role('button',name='Filters',exact=True).click()
    page.get_by_label('Release year').fill('2025')
    page.get_by_label('Max. runtime').fill('120')
    page.get_by_role('button',name='Show results').click()
    page.get_by_role('button',name='Movie filtered 1 · 2025',exact=True).wait_for()
    assert 'year=2025' in page.url and 'maxRuntime=120' in page.url
    page.get_by_role('button',name='Save search',exact=True).click()
    page.get_by_label('Search name').fill('Under two hours')
    page.get_by_role('button',name='Save on this device').click()
    page.get_by_role('link',name='Back to Explore').click()
    page.get_by_role('link',name='Under two hours').click()
    page.get_by_role('button',name='Surprise me').click()
    page.get_by_role('link',name='Test collection').click()
    page.get_by_role('button',name='Missing only').click()
    assert page.locator('.explore-grid .poster-open').count()==1
    page.get_by_role('button',name='Missing sequel',exact=True).click()
    page.get_by_role('link',name='Actor 0',exact=True).click()
    page.get_by_role('button',name='Another film',exact=True).wait_for()
    page.get_by_role('link',name='Back to Explore').click()
    page.get_by_role('link',name='See all popular movies').click()
    grid=page.locator('.explore-grid')
    first=grid.get_by_role('button',name='Movie popular 1 · 2025',exact=True)
    first.wait_for()
    library=grid.get_by_role('button',name='Already here · In library',exact=True)
    library.wait_for()
    hide=page.get_by_role('button',name='Hide library titles')
    hide.click()
    assert not library.count()
    hide.click()
    first.click()
    page.get_by_role('button',name='Next title').click()
    page.locator('dialog h3').get_by_text('Already here').wait_for()
    page.keyboard.press('ArrowLeft')
    page.locator('dialog h3').get_by_text('Movie popular 1').wait_for()
    page.keyboard.press('Escape')
    assert first.evaluate('el => document.activeElement === el')
    assert not writes
    library.hover()
    grid.get_by_role('button',name='Preview trailer',exact=True).nth(1).click()
    page.get_by_text('No trailer available.',exact=True).wait_for()
    page.get_by_role('button',name='View details',exact=True).click()
    page.locator('dialog h3').get_by_text('Already here').wait_for()
    page.keyboard.press('Escape')
    more=page.get_by_role('button',name='Show more',exact=True)
    more.click()
    grid.get_by_role('button',name='Movie popular 2 · 2025',exact=True).wait_for()
    assert first.is_visible()
    assert not more.count()
    grid.get_by_role('button',name='Movie popular 2 · 2025',exact=True).click()
    page.get_by_role('button',name='Save to watchlist',exact=True).click()
    page.get_by_role('button',name='Saved to watchlist',exact=True).wait_for()
    page.keyboard.press('Escape')
    page.get_by_role('link',name='Back to Explore').click()
    page.get_by_role('link',name='Comedy',exact=True).click()
    grid.get_by_role('button',name='Movie 35 popularity.desc 1 · 2025',exact=True).wait_for()
    page.get_by_label('Sort suggestions').select_option(label='Top rated')
    grid.get_by_role('button',name='Movie 35 vote_average.desc 1 · 2025',exact=True).wait_for()
    sources=page.get_by_role('group',name='Search source')
    sources.get_by_role('button',name='TV shows').click()
    page.get_by_role('button',name='Show on_the_air 1 · 2025',exact=True).wait_for()
    sources.get_by_role('button',name='Movies').click()
    page.get_by_role('button',name='Movie popular 1 · 2025',exact=True).wait_for()
    page.get_by_role('button',name='Winter Song · 2020',exact=True).click()
    page.locator('dialog h3').get_by_text('Winter Song').wait_for()
    page.keyboard.press('Escape')
    page.get_by_role('button',name='Winter Song · 2020',exact=True).hover()
    page.get_by_role('button',name='Save Winter Song',exact=True).click()
    page.get_by_role('alert').filter(has_text='Already requested.').wait_for()
    page.get_by_role('button',name='Dismiss notice').click()
    page.get_by_role('button',name='Movie popular 1 · 2025',exact=True).hover()
    page.get_by_role('button',name='Save Movie popular 1',exact=True).click()
    page.get_by_role('button',name='Movie popular 1 · 2025 · Saved',exact=True).wait_for()
    assert writes==[('PUT','Movie popular 2'),('PUT','Winter Song'),('PUT','Movie popular 1')],writes
    page.get_by_label('Search catalog').fill('Long way')
    page.get_by_label('Search catalog').press('Enter')
    page.locator('.discover-result').click()
    page.locator('dialog .synopsis').get_by_text('A trip across the ocean.').wait_for()
    page.get_by_role('button',name='Trailer').wait_for()
    assert not page.locator('.discover-add,.release-dialog,iframe').count()
    assert not requests,requests
    check_width(page)
    page.route('https://www.youtube-nocookie.com/**',lambda r:r.fulfill(content_type='text/html',body='<body>Trailer</body>'))
    page.get_by_role('button',name='Trailer',exact=True).click()
    frame=page.locator('.trailer-player iframe')
    frame.wait_for()
    assert frame.evaluate('el=>Math.abs(el.clientWidth/el.clientHeight-16/9)<0.02')
    assert not page.locator('a[href*="youtube.com/watch"]').count()
    check_width(page)
    page.get_by_role('button',name='Close trailer').click()
    frame.wait_for(state='detached')
    page.unroute('https://www.youtube-nocookie.com/**')
    page.get_by_label('Next cast').click()
    page.wait_for_function("document.querySelector('.detail-cast ul').scrollLeft>0")
    check_width(page)
    page.get_by_role('button',name='Download options').click()
    assert page.get_by_label('Release name').input_value() == 'Long Way Home 2024'
    page.wait_for_function("!document.querySelector('dialog.release-dialog [role=status]')")
    assert [u for u in requests if '/indexers/search' not in u]==[],requests
    check_width(page)
    page.get_by_label('Close releases').click()
    page.route('**/api/v1/rootfolders',lambda r:r.fulfill(json=[
        dict(id='films',name='Films',mediaType='movies'),dict(id='shows',name='Shows',mediaType='tv')]))
    page.route('**/api/v1/qualityprofiles',lambda r:r.fulfill(json=[]))
    additions=[]
    def add(route):
        additions.append(route.request.post_data_json)
        route.fulfill(json=dict(id='new'))
    page.route('**/api/v1/discovery',add)
    page.get_by_role('button',name='Add to library').click()
    form=page.locator('dialog.discover-add')
    form.get_by_label('Library folder').wait_for()
    assert not form.locator('select,input[name=title]').count()
    assert form.get_by_label('Library folder').inner_text()=='Films'
    assert not form.get_by_label('Year (optional)').is_visible()
    check_width(page)
    page.get_by_label('Close library options').click()
    assert not additions
    # With profiles, the dialog preselects what the server would apply and offers no "None".
    page.unroute('**/api/v1/qualityprofiles')
    page.route('**/api/v1/qualityprofiles',lambda r:r.fulfill(json=[
        dict(id='any',name='Any',mediaType=None),dict(id='hd',name='HD-1080p',mediaType='movies'),
        dict(id='uhd',name='Ultra-HD',mediaType='movies'),dict(id='series',name='Series',mediaType='tv')]))
    page.route('**/api/v1/qualityprofiles/defaults',lambda r:r.fulfill(json=dict(movies='uhd',tv='series')))
    page.get_by_role('button',name='Add to library').click()
    profile=form.get_by_label('Quality profile')
    profile.wait_for()
    assert profile.input_value()=='uhd'
    assert profile.locator('option').evaluate_all('os=>os.map(o=>o.value)')==['any','hd','uhd']
    check_width(page)
    form.locator('summary').click()
    form.get_by_label('Year (optional)').fill('2025')
    form.get_by_role('button',name='Add to library').click()
    form.wait_for(state='detached')
    assert len(additions)==1 and additions[0]['title']=='Long Way Home'
    assert additions[0]['year']==2025 and additions[0]['rootFolderId']=='films'
    assert additions[0]['qualityProfileId']=='uhd',additions
    page.unroute('**/api/v1/qualityprofiles/defaults')
    for path in ('discovery','rootfolders','qualityprofiles'):
        page.unroute('**/api/v1/'+path)
    assert page.get_by_label('Search catalog').input_value()=='Long way'
    page.locator('.discover-result').wait_for()
    page.remove_listener('request',record)
    for pat in ('capabilities','for-you','for-you/extras/movie/*','for-you/extras/movie/707','watch-providers/links?*',
                'watch-providers/batch','discovery/search?*','movies/discover?*',
                'tvshows/discover?*','recommendations/*','watchlist/movie/*'):
        page.unroute('**/api/v1/'+pat)
