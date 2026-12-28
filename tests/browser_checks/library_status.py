from urllib.parse import parse_qs

def check_library_status(page):
    page.set_viewport_size({'width':390,'height':844})
    page.route('**/api/v1/capabilities',lambda r:r.fulfill(json={
        'writable':True,'jobs':False,'media':['movies','tv']}))
    for pat in ('for-you','recommendations/*'):
        page.route('**/api/v1/'+pat,lambda r:r.fulfill(json={'cards':[],'lanes':[]}))
    page.route('**/api/v1/watch-providers/batch',lambda r:r.fulfill(json={'providers':{}}))
    page.route('**/api/v1/movies/discover?*',lambda r:r.fulfill(json=dict(page=1,totalPages=1,results=[
        dict(tmdbId=155,title='On the shelf',year=2021)])))
    page.route('**/api/v1/tvshows/discover?*',lambda r:r.fulfill(json=dict(page=1,totalPages=1,results=[])))
    page.route('**/api/v1/discovery/search?*',lambda r:r.fulfill(json=[
        dict(title='Long Way Home',year=2024,providerId='154',image='https://image.tmdb.org/t/p/w500/a.jpg'),
        dict(title='On the shelf',year=2021,providerId='155'),
        dict(title='Fetching',year=2022,providerId='156'),
        dict(title='Half there',year=2023,providerId='157')]))
    added=set()
    lookups=[]
    def status(route):
        from urllib.parse import parse_qs, urlsplit
        query=parse_qs(urlsplit(route.request.url).query)
        body=dict(section=query['section'][0],ids=query['ids'][0].split(','))
        lookups.append(body['ids'])
        known={'155':dict(status='available',libraryId='lib155',downloadId=None,files=1,total=1),
               '156':dict(status='downloading',libraryId='lib156',downloadId='d1',files=0,total=1),
               '157':dict(status='partial',libraryId='lib157',downloadId=None,files=2,total=5)}
        if '154' in added:
            known['154']=dict(status='requested',libraryId='new154',downloadId=None,files=0,total=1)
        route.fulfill(json=dict(items={k:v for k,v in known.items() if k in body['ids']},
                                defaults=dict(rootFolderId='films',qualityProfileId='hd')))
    page.route('**/api/v1/me/library/status?*',status)
    additions=[]
    def add(route):
        additions.append(route.request.post_data_json)
        added.add('154')
        route.fulfill(status=201,json=dict(id='new154'))
    page.route('**/api/v1/discovery',add)
    page.goto('http://127.0.0.1:43337/#/tools/discover/movies')
    page.reload()
    badge=page.get_by_role('link',name='In library · Open On the shelf',exact=True).first
    badge.wait_for()
    assert badge.get_attribute('href')=='#/movies/lib155'
    page.get_by_label('Search catalog').fill('Long way')
    page.get_by_label('Search catalog').press('Enter')
    rows=page.locator('.discover-result')
    rows.nth(3).wait_for()
    # One batched lookup covers the whole result page.
    page.wait_for_function("document.querySelectorAll('.discover-result .library-status').length===3")
    assert sorted(lookups[-1])==['154','155','156','157'],lookups
    assert rows.nth(1).locator('.library-status').inner_text()=='In library'
    assert rows.nth(2).locator('.library-status').inner_text()=='Downloading'
    assert rows.nth(3).locator('.library-status').inner_text()=='Partially available · 2/5'
    assert not rows.nth(0).locator('.library-status').count()
    assert page.get_by_role('link',name='Open On the shelf',exact=True).get_attribute('href')=='#/movies/lib155'
    assert page.get_by_role('link',name='View progress for Fetching',exact=True).get_attribute('href')=='#/tools/activity?download=d1'
    assert page.get_by_role('link',name='Open Half there',exact=True).get_attribute('href')=='#/movies/lib157'
    page.get_by_role('button',name='Add Long Way Home',exact=True).click()
    page.get_by_role('link',name='Open Long Way Home',exact=True).wait_for()
    assert rows.nth(0).locator('.library-status').inner_text()=='Requested'
    assert not page.locator('dialog[open]').count()
    assert len(additions)==1,additions
    a=additions[0]
    assert (a['kind'],a['providerId'],a['title'],a['year'])==('movies','154','Long Way Home',2024),a
    assert (a['rootFolderId'],a['qualityProfileId'])==('films','hd'),a
    page.get_by_role('status').filter(has_text='Long Way Home added.').wait_for()
    assert page.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1')
    for pat in ('capabilities','for-you','recommendations/*','watch-providers/batch','movies/discover?*',
                'tvshows/discover?*','discovery/search?*','me/library/status?*','discovery'):
        page.unroute('**/api/v1/'+pat)
