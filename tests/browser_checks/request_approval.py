def check_request_approval(page):
    from urllib.parse import urlsplit

    original=page.viewport_size
    album='0b6c4f8e-3c5a-4d3e-9a43-6c5b8d6a1f20'
    def item(kind,external,title,year):
        return dict(mediaType=kind,externalId=external,title=title,year=year,votes=1,status='pending',
            createdAt='2026-12-27T10:00:00Z',section=None,id=None,available=False,inQueue=False,
            posterUrl=None,genres=None)
    items=[item('movie','409','City Lights',2022),item('album',album,'Encore',2001),
           item('book','/works/OL5W','Dune',1965),item('album','new:'+album,'Legacy Pick',None)]
    approvals=[]
    def mock(route):
        path=urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['movies','tv','music','books']))
        if path=='requests/pending':
            return route.fulfill(json=dict(items=items))
        if path=='requests/approve':
            body=route.request.post_data_json
            approvals.append(body)
            items[:]=[i for i in items if i['externalId']!=body['externalId']]
            return route.fulfill(json=dict(id='00000000-0000-0000-0000-000000000009'))
        return route.fallback()

    page.route('**/api/v1/**',mock)
    try:
        for size in (dict(width=390,height=844),dict(width=1440,height=900)):
            page.set_viewport_size(size)
            page.goto('http://127.0.0.1:43337/?qa=approval#/tools/watchlist/pending')
            page.get_by_text('Legacy Pick',exact=True).wait_for()
            cards=page.locator('.watchlist li')
            def card(title):
                return cards.filter(has=page.get_by_text(title,exact=True))
            for title in ('City Lights','Encore','Dune'):
                assert card(title).get_by_role('button',name='Approve').count()==1,title
            # A legacy suggestion has no release group ID to verify, so it goes through Search.
            assert not card('Legacy Pick').get_by_role('button',name='Approve').count()
            card('Legacy Pick').get_by_role('link',name='Search').wait_for()
            assert page.locator('.watchlist').evaluate('el=>el.scrollWidth<=el.clientWidth+1'),size
        for title in ('Encore','Dune'):
            card(title).get_by_role('button',name='Approve').click()
            page.get_by_text(title+' approved.',exact=True).wait_for()
        assert approvals==[
            dict(mediaType='album',externalId=album,id=None,title='Encore',year=2001),
            dict(mediaType='book',externalId='/works/OL5W',id=None,title='Dune',year=1965),
        ],approvals
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)
