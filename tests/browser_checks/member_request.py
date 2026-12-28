def check_member_request(page):
    page.set_viewport_size({'width':390,'height':844})
    from urllib.parse import parse_qs, urlsplit
    def member(route):
        data=route.fetch().json()
        route.fulfill(json={**data,'isAdmin':False})
    page.route('**/api/v1/me',member)
    page.route('**/api/v1/capabilities',lambda r:r.fulfill(json={'writable':True,'jobs':False,'media':['movies','tv']}))
    for pat in ('for-you','recommendations/*'):
        page.route('**/api/v1/'+pat,lambda r:r.fulfill(json={'cards':[],'lanes':[]}))
    page.route('**/api/v1/watch-providers/batch',lambda r:r.fulfill(json={'providers':{}}))
    lane=lambda kind:dict(page=1,totalPages=1,results=[dict(tmdbId=301,title=kind+' wish',year=2024),
                                                       dict(tmdbId=302,title=kind+' owned',year=2023)])
    page.route('**/api/v1/movies/discover?*',lambda r:r.fulfill(json=lane('Movie')))
    page.route('**/api/v1/tvshows/discover?*',lambda r:r.fulfill(json=lane('Show')))
    asked=set()
    def status(route):
        ids=parse_qs(urlsplit(route.request.url).query)['ids'][0].split(',')
        items={'302':dict(status='available',libraryId='lib302',downloadId=None,files=1,total=1)}
        if '301' in asked:
            items['301']=dict(status='requested',libraryId=None,downloadId=None,files=0,total=0)
        route.fulfill(json=dict(items={k:v for k,v in items.items() if k in ids},defaults=None))
    page.route('**/api/v1/me/library/status?*',status)
    writes=[]
    def write(route):
        req=route.request
        writes.append((req.method,urlsplit(req.url).path.split('/api/v1/')[1],req.post_data_json))
        if '/me/requests/' in req.url:
            asked.add('301')
        route.fulfill(status=204)
    for pat in ('watchlist/**','me/requests/**','discovery'):
        page.route('**/api/v1/'+pat,write)
    try:
        for kind,media,label in (('movies','movie','Movie'),('tvshows','tv','Show')):
            writes.clear()
            asked.clear()
            page.goto('http://127.0.0.1:43337/#/tools/discover/'+kind)
            page.reload()
            page.get_by_role('heading',name='Explore').wait_for()
            owned=page.get_by_role('link',name=f'In library · Open {label} owned',exact=True).first
            owned.wait_for()
            assert not page.get_by_role('button',name=f'Add {label} wish').count()
            page.get_by_role('button',name=f'{label} wish · 2024',exact=True).first.hover()
            page.get_by_role('button',name=f'Request {label} wish',exact=True).first.click()
            page.locator('.poster-tile .library-status[data-status=requested]').first.wait_for()
            assert [(m,p) for m,p,_ in writes]==[('PUT',f'watchlist/{media}/301'),('PUT',f'me/requests/{media}/301')],writes
            assert writes[1][2]==({'season':-1} if media=='tv' else {}),writes
    finally:
        for pat in ('me','capabilities','for-you','recommendations/*','watch-providers/batch','movies/discover?*',
                    'tvshows/discover?*','me/library/status?*','watchlist/**','me/requests/**','discovery'):
            page.unroute('**/api/v1/'+pat)
        # Back to the real administrator session.
        page.goto('http://127.0.0.1:43337/#/')
        page.reload()
        page.get_by_label('Library overview').wait_for()
