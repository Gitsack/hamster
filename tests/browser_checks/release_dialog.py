from browser_helpers import check_width

def check_release_dialog(page):
    from urllib.parse import parse_qs, urlsplit

    original=page.viewport_size
    show='00000000-0000-0000-0000-000000000001'
    prefix='tvshows/'+show
    show_data=dict(id=show,title='Harbor Lights',year=2026,episodeCount=4,downloadedEpisodeCount=2,
                   seasons=[dict(seasonNumber=n,episodes=[
                       dict(id=str(n),episodeNumber=1,title='Arrival',hasFile=True),
                       dict(id=str(n)+'b',episodeNumber=2,title='The Crossing',requested=True,hasFile=False)])
                       for n in (1,2)])
    searches=[]
    posts=[]
    options=[]
    pending=[]
    release=dict(title='Harbor.Lights.1080p',token='first',protocol='usenet',indexer='News',size=4500)
    def mock(route):
        url=urlsplit(route.request.url)
        path=url.path.removeprefix('/api/v1/')
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['tv']))
        if path=='tvshows':
            return route.fulfill(json=[show_data])
        if path==prefix:
            return route.fulfill(json=show_data)
        if path in ('qualityprofiles','downloadclients'):
            options.append(path)
            return route.fulfill(json=[dict(id='option',name='Custom',enabled=True)])
        if path.endswith('/releases'):
            searches.append((path,parse_qs(url.query)['q'][0]))
            if '/episodes/1/' in path:
                pending.append(route)
                return
            return route.fulfill(json=dict(sources=1,skippedIndexers=[],results=[
                release,dict(release,title='Harbor.Lights.480p',token='second',accepted=False)],
                clients=[dict(id='client',name='Downloader',protocol='usenet')]))
        if path.startswith(prefix+'/') and route.request.method=='POST':
            posts.append((path,route.request.post_data_json))
            return route.fulfill(json=dict(found=True,release=release,profile='HD',
                confirmToken='ok',client=dict(name='Downloader'),skippedIndexers=[]))
        return route.fallback()

    page.route('**/api/v1/**',mock)
    try:
        page.set_viewport_size(dict(width=375,height=812))
        page.goto('http://127.0.0.1:43337/?qa=releases#/tvshows')
        page.get_by_role('button',name='Find releases for Harbor Lights').click()
        dialog=page.locator('dialog.release-dialog')
        def press(name):
            dialog.get_by_role('button',name=name,exact=True).click()
        # Best match is in front and searches alone. The list waits until it is opened.
        dialog.get_by_role('button',name='Confirm download').wait_for()
        assert posts==[(prefix+'/search',{})] and not searches
        press('All releases')
        dialog.locator('.release-item').first.wait_for()
        assert searches==[(prefix+'/releases','Harbor Lights 2026')]
        assert not dialog.get_by_role('checkbox').count() and not options and len(posts)==1
        check_width(page)
        episode=dialog.get_by_label('Episode',exact=True)
        with page.expect_request('**/episodes/1/releases?*'):
            episode.select_option('1')
        episode.select_option('1b')
        dialog.locator('.release-item').first.wait_for()
        assert searches[-1]==(prefix+'/episodes/1b/releases','Harbor Lights 2026 S01E02')
        pending.pop().fulfill(json=dict(sources=1,results=[],clients=[],skippedIndexers=[]))
        posts.clear()
        press('Edit search')
        query=dialog.get_by_label('Release name')
        query.fill('Other spelling')
        query.press('Enter')
        press('Filters')
        dialog.get_by_label('Filter results').fill('480p')
        dialog.get_by_label('Sort releases').select_option('size')
        press('Sort direction: Largest first')
        with page.expect_response('**/episodes/1b/releases?*'):
            press('Refresh releases')
        assert searches[-2:]==[(prefix+'/episodes/1b/releases','Other spelling')]*2
        assert dialog.get_by_label('Filter results').input_value()=='480p'
        assert dialog.get_by_label('Sort releases').input_value()=='size'
        dialog.get_by_role('button',name='Sort direction: Smallest first').wait_for()
        assert dialog.locator('.release-item').count()==1
        press('Download Harbor.Lights.480p')
        assert not dialog.get_by_label('Download client').count() and not posts
        press('Queue anyway')
        dialog.get_by_text('Queued',exact=True).wait_for()
        assert posts==[(prefix+'/episodes/1b/download',dict(token='second',downloadClientId='client',overrideProfile=True))]
        # Opening the tab looks for a match by itself. An edited search goes along.
        press('Best match')
        dialog.get_by_role('button',name='Confirm download').wait_for()
        assert posts[1:]==[(prefix+'/episodes/1b/search',dict(q='Other spelling'))]
        assert not options and not dialog.get_by_label('Look for').count()
        episode.select_option('')
        dialog.get_by_role('button',name='Confirm download').wait_for()
        assert posts[2:]==[(prefix+'/search',dict())]
        # A changed choice drops the earlier match and waits for an explicit preview.
        dialog.get_by_label('Look for').select_option('/season/2/redownload')
        assert not dialog.get_by_role('button',name='Confirm download').count()
        press('Profile & client')
        dialog.get_by_label('Quality profile').select_option('option')
        assert len(posts)==3
        press('Preview new copy')
        press('Confirm download')
        dialog.get_by_text('Added to queue.',exact=False).wait_for()
        assert posts[3:]==[(prefix+'/season/2/redownload',dict(qualityProfileId='option')),
                           (prefix+'/season/2/redownload',dict(confirmToken='ok'))]
        check_width(page)
        page.keyboard.press('Escape')
        dialog.wait_for(state='detached')
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)
