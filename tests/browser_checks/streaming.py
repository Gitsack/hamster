from browser_helpers import check_width

def check_streaming(page):
    batches = []
    provider = dict(id=1, name='Cinema', offer='flatrate')
    def titles(route):
        row = route.fetch().json()[0]
        route.fulfill(json=[dict(row, id=row['id'] if n==1 else str(n),
                                 tmdbId=str(n), title=f'Film {n:02}') for n in range(1,51)])
    def batch(route):
        ids = route.request.post_data_json['tmdbIds']
        batches.extend(ids)
        route.fulfill(json={'providers':{i:[provider] for i in ids}})
    page.route('**/api/v1/for-you/extras/movie/*',lambda r:r.fulfill(json={
        'cast':[dict(name=f'Actor {i}',character=f'Character {i}') for i in range(8)]}))
    page.route('**/api/v1/movies/*/similar',lambda r:r.fulfill(json={'results':[
        dict(tmdbId=str(i),year=2024,title='Related '+str(i)) for i in range(51,60)]}))
    page.route('**/api/v1/movies',titles)
    page.route('**/api/v1/watch-providers/batch',batch)
    page.route('**/api/v1/watch-providers/links?*',lambda route:route.fulfill(json={
        'configured':True,'links':[
            dict(provider,url='https://example.invalid/watch',direct=True),
            dict(id=2,name='Long running streaming service name',offer='rent',
                 url='https://example.invalid/rent',direct=False)]}))
    page.route('**/api/v1/movies/*',lambda route:route.fulfill(json=dict(route.fetch().json(),tmdbId='1')))
    page.reload()
    page.locator('.movie .stream-badges b').first.wait_for()
    assert '1' in batches and '50' not in batches,batches
    page.locator('.movie').first.click()
    services=page.get_by_role('group',name='Where to watch')
    service=services.get_by_role('link',name='Watch on Cinema · Subscription')
    assert service.get_attribute('href') == 'https://example.invalid/watch'
    assert service.get_attribute('target') == '_blank'
    assert services.get_by_text('Rent',exact=True).is_visible()
    assert 'JustWatch' not in page.locator('dialog[open]').inner_text()
    page.set_viewport_size({'width':320,'height':800})
    assert services.locator('a, small').evaluate_all('links=>links.every(a=>a.scrollWidth <= a.clientWidth)')
    assert services.get_by_text('Subscription',exact=True).evaluate('s=>s.offsetHeight<20')
    check_width(page)
    page.set_viewport_size({'width':1280,'height':845})
    page.locator('.similar-panel').scroll_into_view_if_needed()
    page.get_by_role('button',name='Next similar titles').wait_for()
    tile=page.locator('.detail-similar .poster-open').first
    tile.scroll_into_view_if_needed()
    tile.locator('.stream-badges b').wait_for()
    assert tile.evaluate('''tile=>{
        const poster=tile.getBoundingClientRect()
        const badge=tile.querySelector('.stream-badges').getBoundingClientRect()
        return badge.left>=poster.left && badge.right<=poster.right && badge.bottom<=poster.bottom
    }''')
    tile.click()
    page.locator('dialog h3').get_by_text('Related 51',exact=True).wait_for()
    assert not page.locator('.release-dialog').count()
    page.keyboard.press('Escape')
    page.locator('dialog h3').get_by_text('Related 51',exact=True).wait_for(state='detached')
    assert page.locator('dialog[open]').count()==1
    check_width(page)
    page.set_viewport_size({'width':390,'height':844})
    check_width(page)
    page.get_by_role('button',name='Next similar titles').click()
    page.wait_for_function("document.querySelector('.detail-similar ul').scrollLeft>0")
    page.get_by_role('button',name='Next cast').click()
    page.wait_for_function("document.querySelector('.detail-cast ul').scrollLeft>0")
    check_width(page)
    assert page.locator('.detail-cast li span').first.bounding_box()['width'] >= 80
    page.set_viewport_size({'width':1280,'height':845})
    check_width(page)
    page.keyboard.press('Escape')
    page.locator('.movie').last.scroll_into_view_if_needed()
    page.locator('.movie').last.locator('.stream-badges b').wait_for()
    assert '50' in batches and len(set(batches)) == len(batches),batches
    page.unroute('**/api/v1/for-you/extras/movie/*')
    page.unroute('**/api/v1/movies/*/similar')
    page.unroute('**/api/v1/movies')
    page.unroute('**/api/v1/movies/*')
    page.unroute('**/api/v1/watch-providers/batch')
    page.unroute('**/api/v1/watch-providers/links?*')
