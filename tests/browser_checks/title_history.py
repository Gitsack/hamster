from browser_helpers import check_width

def check_title_history(page):
    from urllib.parse import parse_qs, urlsplit

    original=page.viewport_size
    movie='00000000-0000-0000-0000-000000000011'
    show='00000000-0000-0000-0000-000000000012'
    film=dict(id=movie,title='Quiet Coast',year=2025)
    series=dict(id=show,title='Harbor Lights',seasons=[dict(seasonNumber=n,episodes=[
        dict(id='ep'+str(n),episodeNumber=1,title='Arrival',hasFile=False)]) for n in (1,2)])
    source='Harbor.Lights.S02E01.1080p.'+'LongReleaseName'*6+'.mkv'
    requests=[]
    def event(kind,**media):
        return dict(id=kind+str(len(requests)),eventType=kind,createdAt='2026-03-15T13:00:00Z',
                    sourceTitle=source,quality='WEBDL-1080p',data=dict(error='Disk full'),media=media)
    def mock(route):
        url=urlsplit(route.request.url)
        path=url.path.removeprefix('/api/v1/')
        params={k:v[0] for k,v in parse_qs(url.query).items()}
        if path=='capabilities':
            return route.fulfill(json=dict(writable=False,jobs=False,media=['movies','tv']))
        if path=='movies':
            return route.fulfill(json=[film])
        if path=='movies/'+movie:
            return route.fulfill(json=film)
        if path=='tvshows':
            return route.fulfill(json=[series])
        if path=='tvshows/'+show:
            return route.fulfill(json=series)
        if path=='history':
            requests.append(params)
            rows=[]
            if params.get('movieId')==movie and 'eventType' not in params:
                rows=[event('grabbed',movieId=movie,movieTitle='Quiet Coast'),
                      event('import_failed',movieId=movie,movieTitle='Quiet Coast')]
            if params.get('seasonNumber')=='2':
                rows=[event('download_failed',tvShowId=show,tvShowTitle='Harbor Lights',
                            seasonNumber=2,episodeNumber=1,episodeTitle='Arrival')]
            return route.fulfill(json=dict(data=rows,meta=dict(total=len(rows)*20,currentPage=1,lastPage=1)))
        return route.fallback()

    def fits():
        check_width(page)
        assert page.evaluate('document.body.scrollWidth <= innerWidth')

    page.route('**/api/v1/**',mock)
    try:
        page.set_viewport_size(dict(width=390,height=844))
        page.goto('http://127.0.0.1:43337/?qa=history#/movies/'+movie)
        history=page.locator('dialog details.title-history')
        history.locator('summary').click()
        history.locator('.activity-transfer').nth(1).wait_for()
        assert requests[-1]=={'limit':'20','movieId':movie}, requests
        history.get_by_text('Disk full').wait_for()
        history.get_by_text('Latest 2 of 40').wait_for()
        assert history.get_by_role('link',name='Open in Activity').get_attribute('href')=='#/tools/activity/history?movieId='+movie
        fits()
        history.get_by_role('combobox',name='Filter events').select_option('failures')
        history.get_by_text('No matching events.').wait_for()
        assert requests[-1]['eventType']=='download_failed,import_failed', requests
        assert 'event=failures' in history.get_by_role('link',name='Open in Activity').get_attribute('href')

        page.goto('http://127.0.0.1:43337/?qa=history#/tvshows/'+show)
        history.locator('summary').click()
        history.get_by_text('No grabs, imports or failures recorded for this title yet.').wait_for()
        assert requests[-1]=={'limit':'20','tvShowId':show}, requests
        history.get_by_role('combobox',name='Season').select_option('2')
        history.locator('.activity-transfer').wait_for()
        assert requests[-1]=={'limit':'20','tvShowId':show,'seasonNumber':'2'}, requests
        history.get_by_text('Harbor Lights · S02E01 · Arrival').wait_for()
        assert history.get_by_role('link',name='Open in Activity').get_attribute('href')=='#/tools/activity/history?tvShowId='+show+'&seasonNumber=2'
        fits()
        history.get_by_role('combobox',name='Episode').select_option('ep2')
        history.get_by_text('No matching events.').wait_for()
        assert requests[-1]=={'limit':'20','episodeId':'ep2'}, requests
        page.set_viewport_size(dict(width=1440,height=900))
        fits()
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)
