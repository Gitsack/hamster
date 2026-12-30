from browser_helpers import check_width

def check_episode_actions(page):
    from urllib.parse import parse_qs, urlsplit

    original=page.viewport_size
    show='00000000-0000-0000-0000-000000000002'
    prefix='tvshows/'+show
    episodes=[dict(id='second',episodeNumber=1,title='Return',requested=False,hasFile=False)]
    data=dict(id=show,title='Harbor Lights',year=2026,episodeCount=2,downloadedEpisodeCount=1,
              seasons=[dict(seasonNumber=1,episodes=[
                  dict(id='first',episodeNumber=1,title='Arrival',hasFile=True)]),
                       dict(seasonNumber=2,episodes=episodes)])
    searches=[]
    writes=[]
    def mock(route):
        url=urlsplit(route.request.url)
        path=url.path.removeprefix('/api/v1/')
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['tv']))
        if path=='tvshows':
            return route.fulfill(json=[data])
        if path==prefix:
            return route.fulfill(json=data)
        if path.startswith(('tags','me/library')):
            return route.fulfill(json=[])
        if path.endswith('/releases'):
            searches.append((path,parse_qs(url.query)['q'][0]))
            return route.fulfill(json=dict(sources=1,results=[],clients=[],skippedIndexers=[]))
        if path.endswith('/search'):
            return route.fulfill(json=dict(found=False,sources=1,considered=0,skippedIndexers=[]))
        if path.startswith(prefix+'/') and route.request.method!='GET':
            body=route.request.post_data_json
            writes.append((route.request.method,path,body))
            if path.endswith('/second/request'):
                episodes[0]['requested']=body['requested']
            if path.endswith('/season/2/episodes'):
                episodes.append(dict(id='added',episodeNumber=2,title=body['titles'][0],hasFile=False))
            if path.endswith('/episodes/added'):
                episodes.pop()
            return route.fulfill(json={})
        return route.fallback()

    page.route('**/api/v1/**',mock)
    try:
        page.set_viewport_size(dict(width=320,height=780))
        page.goto('http://127.0.0.1:43337/?qa=episodes#/tvshows/'+show)
        guide=page.locator('.episode-list')
        def button(name):
            return guide.get_by_role('button',name=name,exact=True)
        page.get_by_role('button',name='More actions',exact=True).click()
        menu=page.locator('.item-tools')
        menu.get_by_text('Metadata',exact=True).wait_for()
        assert 'Manage episodes' not in menu.inner_text() and 'Rename' not in menu.inner_text()
        page.keyboard.press('Escape')
        button('Manage episodes').click()
        assert not button('Remove S01E01').count()
        button('Season 2').click()
        button('Add episodes').click()
        form=guide.locator('.add-episodes')
        assert form.locator('[name=season]').input_value()=='2'
        assert form.locator('[name=first]').input_value()=='2'
        check_width(page)
        form.locator('textarea').fill('Departure')
        button('Add episodes').click()
        button('Remove S02E02').wait_for()
        assert writes==[('POST',prefix+'/season/2/episodes',dict(firstEpisode=2,titles=['Departure'],requested=False))]
        page.once('dialog',lambda dialog:dialog.accept())
        button('Remove S02E02').click()
        button('Remove S02E02').wait_for(state='detached')
        assert writes[-1]==('DELETE',prefix+'/episodes/added',dict(confirm=True))
        button('Request S02E01').click()
        button('Unrequest S02E01').wait_for()
        assert not button('Remove S02E01').count()
        button('Done managing episodes').click()
        button('Find releases for S02E01').click()
        dialog=page.locator('dialog.release-dialog')
        dialog.get_by_role('button',name='All releases',exact=True).click()
        dialog.get_by_role('button',name='Refresh releases').wait_for()
        assert dialog.get_by_label('Episode',exact=True).input_value()=='second'
        assert searches==[(prefix+'/episodes/second/releases','Harbor Lights 2026 S02E01')]
        check_width(page)
        page.keyboard.press('Escape')
        dialog.wait_for(state='detached')
        assert button('Season 2').get_attribute('aria-pressed')=='true'
        button('Unrequest S02E01').click()
        button('Request S02E01').wait_for()
        assert writes[2:]==[('POST',prefix+'/episodes/second/request',dict(requested=b)) for b in (True,False)]
        check_width(page)
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)
