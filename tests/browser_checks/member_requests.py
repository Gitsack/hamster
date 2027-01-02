from browser_helpers import check_width

def check_member_requests(page):
    """Members get their own requests and progress, never the shared queue's internals."""
    from urllib.parse import urlsplit

    original=page.viewport_size
    ids=['00000000-0000-0000-0000-00000000004'+str(n) for n in range(6)]
    titles=['City Lights','Night Train','Harbor Lights','Silver Coast','Old Mill','Lost Signal']
    states=['pending','requested','downloading','available','declined','failed']
    items=[dict(mediaType='movie',externalId=str(400+n),title=title,year=2024,status=state,
        createdAt='2026-12-2'+str(n)+'T10:00:00Z',section='movies' if state!='pending' else None,
        id=ids[n] if state!='pending' else None,available=state=='available',inQueue=state=='requested',
        progress=43 if state=='downloading' else None,posterUrl=None,genres=None,votes=None)
        for n,(title,state) in enumerate(zip(titles,states))]
    movies=[dict(id=ids[n],title=titles[n],year=2024,requested=True,hasFile=False,genres=[]) for n in (1,2)]
    transfer=dict(id='job',title='Harbor Lights',movieId=ids[2],status='downloading',progress=43,
        media=dict(movieId=ids[2],movieTitle='Harbor Lights'),createdAt='2026-12-28T10:00:00Z')
    failed=dict(transfer,id='broken',title='Lost Signal',movieId=ids[5],status='failed',severity='error',
        media=dict(movieId=ids[5],movieTitle='Lost Signal'))
    writes=[]
    admin=[False]
    def fits():
        assert page.evaluate('document.documentElement.scrollWidth<=innerWidth'),page.url
    def mock(route):
        path=urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path=='me':
            return route.fulfill(json=dict(id=ids[0],email='sam@example.test',fullName='Sam',isAdmin=admin[0]))
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['movies']))
        if path=='me/requests':
            return route.fulfill(json=dict(items=items))
        if path=='me/watchlist':
            return route.fulfill(json=dict(items=[items[1]]))
        if path=='requests/pending':
            return route.fulfill(json=dict(items=[] if writes else [dict(items[0],votes=2)]))
        if path=='requests/decline':
            writes.append(route.request.post_data_json)
            return route.fulfill(status=204)
        if path=='activity/counts':
            return route.fulfill(json=dict(active=1,importing=0,failed=1,failedRoutine=0,archived=0,
                stuckImporting=0,unmatchedPending=0,unreachable=[]))
        if path=='queue':
            return route.fulfill(json=[transfer])
        if path=='queue/history':
            return route.fulfill(json=dict(data=[failed],meta=dict(lastPage=1,currentPage=1,total=1)))
        if path=='movies':
            return route.fulfill(json=movies)
        if path.startswith('movies/') and path.count('/')==1:
            return route.fulfill(json=next(m for m in movies if m['id']==path.split('/')[1]))
        return route.fallback()

    base='http://127.0.0.1:43337/?qa=member'
    page.route('**/api/v1/**',mock)
    try:
        page.set_viewport_size(dict(width=1440,height=900))
        page.goto(base+'#/tools/watchlist/requests')
        # Old bookmarks land on the page that replaced the tab.
        page.wait_for_function("location.hash === '#/requests'")
        page.get_by_role('heading',name='My requests').wait_for()
        nav=page.locator('.desktop-sidebar nav')
        assert nav.locator('a').all_text_contents()==[
            'Dashboard','Library','Watchlist','Requests','Calendar','Search','Activity']
        assert nav.locator('[aria-current=page]').inner_text()=='Requests'
        for size in (dict(width=1440,height=900),dict(width=390,height=844)):
            page.set_viewport_size(size)
            for title,label in zip(titles,['Awaiting approval','Approved','Downloading · 43%',
                                           'Available','Declined','Needs attention']):
                card=page.locator('.watchlist li').filter(has=page.get_by_text(title,exact=True))
                assert card.locator('.watch-status').inner_text()==label,title
            fits()
        page.get_by_label('Request status').select_option('declined')
        assert page.locator('.watchlist li').count()==1

        # Saving is not a request, so a wanted title was never approved for this member.
        page.goto(base+'#/tools/watchlist')
        page.get_by_role('heading',name='Saved titles').wait_for()
        page.locator('.watchlist li .watch-status').get_by_text('Requested',exact=True).wait_for()

        # Only a title that is moving shows progress in its details.
        page.goto(base+'#/movies/'+ids[2])
        hero=page.locator('dialog .feature-status')
        hero.get_by_text('Downloading · 43%',exact=True).wait_for()
        assert page.get_by_label('Download progress for Harbor Lights').evaluate('el=>el.value')==43
        check_width(page)
        page.goto(base+'#/movies/'+ids[1])
        hero.get_by_text('Requested',exact=True).wait_for()
        assert not hero.locator('progress').count()

        page.goto(base+'#/tools/activity')
        page.locator('.activity-transfer').filter(has_text='Lost Signal').get_by_text(
            'An administrator can try another release.',exact=False).wait_for()
        assert not page.locator('.activity-transfer button').count()

        # Administrators answer from the review tab.
        admin[0]=True
        page.goto('http://127.0.0.1:43337/?qa=review#/tools/watchlist/pending')
        page.get_by_role('button',name='Decline',exact=True).click()
        page.get_by_role('button',name='Decline request').click()
        page.get_by_text('City Lights declined.',exact=True).wait_for()
        page.get_by_role('heading',name='No pending requests').wait_for()
        assert writes==[dict(mediaType='movie',externalId='400')],writes
        fits()
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)
