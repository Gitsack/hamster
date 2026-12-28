from browser_helpers import check_width

# The partial-failure scenario deliberately rejects one season request.
EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/tvshows/00000000-0000-0000-0000-000000000003/season/5/request', 409)]

def check_season_requests(page):
    from urllib.parse import urlsplit

    original=page.viewport_size
    show='00000000-0000-0000-0000-000000000003'
    prefix='tvshows/'+show
    seasons=[dict(seasonNumber=n,episodes=[dict(
        id=str(n),episodeNumber=1,title='Arrival',hasFile=n==1,
        downloading=n==3,requested=n==4,airDate='2999-01-01' if n==6 else None
    )]) for n in (0,1,2,3,4,5,6)]
    data=dict(id=show,title='Harbor Lights',seasons=seasons)
    writes=[]
    def mock(route):
        path=urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['tv']))
        if path=='tvshows':
            return route.fulfill(json=[data])
        if path==prefix:
            return route.fulfill(json=data)
        if path.startswith(prefix+'/season/') and route.request.method=='POST':
            n=int(path.split('/')[-2])
            writes.append((path,route.request.post_data_json))
            if n==5 and len(writes)==2:
                return route.fulfill(status=409,json=dict(error='Try again.'))
            seasons[n]['episodes'][0]['requested']=True
            return route.fulfill(json=dict(seasonNumber=n,requested=True))
        return route.fallback()

    page.route('**/api/v1/**',mock)
    try:
        page.set_viewport_size(dict(width=375,height=760))
        page.goto('http://127.0.0.1:43337/?qa=seasons#/tvshows/'+show)
        guide=page.locator('.episode-list')
        def button(name):
            return guide.get_by_role('button',name=name,exact=True)
        button('Season 1').press('ArrowRight')
        assert button('Season 2').get_attribute('aria-pressed')=='true'
        button('Request seasons').click()
        picker=page.locator('dialog.season-picker')
        def checkbox(name):
            return picker.get_by_role('checkbox',name=name,exact=True)
        for n in (1,3,4):
            assert checkbox('Season '+str(n)).is_disabled()
        picker.get_by_text('All regular seasons').click()
        assert not checkbox('Specials').is_checked()
        picker.get_by_text('3 new episodes · 1 upcoming').wait_for()
        check_width(page)
        picker.get_by_text('Clear',exact=True).click()
        assert not picker.locator('input:checked').count()
        page.keyboard.press('Escape')
        picker.wait_for(state='detached')
        assert not writes

        page.set_viewport_size(dict(width=1440,height=900))
        button('Request seasons').click()
        checkbox('Season 2').check()
        checkbox('Season 5').check()
        picker.get_by_text('Request 2 seasons').click()
        picker.get_by_text('Season 5: Try again.',exact=False).wait_for()
        assert checkbox('Season 2').is_disabled() and checkbox('Season 5').is_checked()
        picker.get_by_text('Request 1 season',exact=True).click()
        picker.wait_for(state='detached')
        guide.get_by_role('combobox',name='Season').select_option('0')
        button('Request season').click()
        guide.get_by_text('Specials requested.',exact=True).wait_for()
        assert writes==[(prefix+'/season/'+str(n)+'/request',dict(requested=True)) for n in (2,5,5,0)]
        assert not button('Request season').count()
        check_width(page)
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)
