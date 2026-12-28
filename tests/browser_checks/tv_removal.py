from browser_helpers import check_width

def check_tv_removal(page):
    # Intercept all writes. The server used by browser smoke is read-only.
    original=page.viewport_size
    reviews=[]
    confirmed=[]
    def series(route):
        show=route.fetch().json()
        show['seasons'][0]['episodes'][0]['requested']=True
        route.fulfill(json=show)
    def preview(route):
        choice=route.request.post_data_json
        reviews.append(choice)
        route.fulfill(json=dict(token=str(len(reviews)),title='Skyline',
            seasonNumber=choice.get('seasonNumber'),deleteFiles=choice['deleteFiles'],
            episodeCount=1,files=[dict(id='file',path='Skyline/S01E01.mkv',bytes=5000)]))
    def confirm(route):
        confirmed.append(route.request.post_data_json)
        route.fulfill(json={'deleted':0})
    handlers={
        'capabilities':lambda r:r.fulfill(json=dict(writable=True,jobs=False,media=['tv'])),
        'tvshows/*':series,
        'tvshows/*/removal/preview':preview,
        'tvshows/*/removal/confirm':confirm,
    }
    for path,handler in handlers.items():
        page.route('**/api/v1/'+path, handler)
    try:
        page.set_viewport_size(dict(width=320,height=780))
        page.goto('http://127.0.0.1:43337/?qa=tv#/tvshows')
        page.locator('.movie').first.click()
        page.locator('.episode-list').get_by_role('button',name='Unrequest season').click()
        dialog=page.locator('dialog.tv-removal')
        disk=dialog.get_by_role('checkbox')
        disk.wait_for()
        assert not disk.is_checked() and reviews==[dict(seasonNumber=1,deleteFiles=False)]
        disk.check()
        dialog.get_by_role('button',name='Delete permanently').wait_for()
        page.wait_for_function("document.querySelector('.tv-removal .destroy:enabled')")
        assert reviews[-1]==dict(seasonNumber=1,deleteFiles=True)
        check_width(page)
        page.keyboard.press('Escape')
        dialog.wait_for(state='detached')
        assert not confirmed
        page.get_by_role('button',name='More actions',exact=True).click()
        page.locator('.item-tools').get_by_role('button',name='Remove from library').click()
        disk.wait_for()
        assert not disk.is_checked() and reviews[-1]==dict(deleteFiles=False)
        dialog.get_by_role('button',name='Remove from library').click()
        page.wait_for_function("location.hash === '#/tvshows'")
        assert confirmed==[dict(token=str(len(reviews)),confirm='keep')]
    finally:
        for path,handler in handlers.items():
            page.unroute('**/api/v1/'+path,handler)
        page.set_viewport_size(original)
