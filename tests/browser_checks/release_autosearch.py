from browser_helpers import check_width

def check_release_autosearch(page):
    from urllib.parse import parse_qs, urlsplit

    searches=[]
    def indexers(route):
        q=parse_qs(urlsplit(route.request.url).query)['q'][0]
        searches.append(q)
        route.fulfill(json=dict(sources=1,skippedIndexers=[],results=[
            dict(title=q.replace(' ','.')+'.1080p',token='t'+str(len(searches)),protocol='usenet',indexer='News',size=4500)],clients=[]))
    page.route('**/api/v1/capabilities',lambda r:r.fulfill(json={'writable':True,'jobs':False,'media':['movies','tv']}))
    for pat in ('for-you','recommendations/*'):
        page.route('**/api/v1/'+pat,lambda r:r.fulfill(json={'cards':[],'lanes':[]}))
    page.route('**/api/v1/watch-providers/*',lambda r:r.fulfill(json={'providers':{},'links':[]}))
    page.route('**/api/v1/movies/discover?*',lambda r:r.fulfill(json=dict(page=1,totalPages=1,results=[])))
    page.route('**/api/v1/tvshows/discover?*',lambda r:r.fulfill(json=dict(page=1,totalPages=1,results=[])))
    page.route('**/api/v1/me/library/status?*',lambda r:r.fulfill(json=dict(items={},defaults={})))
    page.route('**/api/v1/discovery/search?*',lambda r:r.fulfill(json=[
        dict(title='Long Way Home',year=2024,providerId='154',overview='A trip across the ocean.')]))
    page.route('**/api/v1/for-you/extras/movie/*',lambda r:r.fulfill(json={'key':None,'cast':[]}))
    page.route('**/api/v1/indexers/search?*',indexers)
    try:
        # The standalone Direct tab never searches on its own.
        page.goto('http://127.0.0.1:43337/#/tools/discover/direct')
        page.get_by_label('Release name').wait_for()
        page.wait_for_timeout(300)
        assert not searches,searches
        page.goto('http://127.0.0.1:43337/#/tools/discover/movies')
        page.get_by_label('Search catalog').fill('Long way')
        page.get_by_label('Search catalog').press('Enter')
        page.locator('.discover-result').click()
        with page.expect_request('**/api/v1/indexers/search?*'):
            page.get_by_role('button',name='Download options').click()
        dialog=page.locator('dialog.release-dialog')
        dialog.locator('.release-item').wait_for()
        assert searches==['Long Way Home 2024'],searches
        assert dialog.get_by_label('Release name').input_value()=='Long Way Home 2024'
        # The form stays open so the user can refine and search again.
        dialog.get_by_label('Release name').fill('Long Way Home 4K')
        dialog.get_by_label('Release name').press('Enter')
        dialog.get_by_text('Long.Way.Home.4K.1080p',exact=False).wait_for()
        assert searches==['Long Way Home 2024','Long Way Home 4K'],searches
        check_width(page)
    finally:
        for pat in ('capabilities','for-you','recommendations/*','watch-providers/*','movies/discover?*',
                    'for-you/extras/movie/*','tvshows/discover?*','me/library/status?*','discovery/search?*','indexers/search?*'):
            page.unroute('**/api/v1/'+pat)
