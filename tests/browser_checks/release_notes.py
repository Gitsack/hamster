from browser_helpers import check_width

def check_release_notes(page):
    """Reasons for a lower rank are readable on both sizes and never look like a rejection."""
    original=page.viewport_size
    film=dict(id='f1',title='North Harbor',year=2026,hasFile=False,requested=True)
    bare=dict(title='North.Harbor.2026.1080p.x264-GRP',token='a',protocol='usenet',indexer='News',size=2_400_000_000,
              accepted=True,score=4400,rejections=[],customFormats=[],bitrate=dict(mbps=2.7,low=True,usual=5),
              quality=dict(name='Web 1080p',codec='x264',audioCodec=None,hdr=None,languages=[]),
              notes=['Source not stated. Ranked below releases that name Web as their source.',
                     'Low estimated bitrate: about 2.7 Mbps. 1080p x264 usually has at least 5.0 Mbps.'])
    full=dict(bare,title='North.Harbor.2026.1080p.WEB-DL.H.264-GRP',token='b',notes=[],score=5000,bitrate=dict(missing='runtime'))
    def mock(route):
        path=route.request.url.split('/api/v1/')[1].split('?')[0]
        if path=='capabilities': return route.fulfill(json=dict(writable=True,jobs=False,media=['movies']))
        if path=='movies': return route.fulfill(json=[film])
        if path=='movies/f1': return route.fulfill(json=film)
        if path=='movies/f1/releases':
            return route.fulfill(json=dict(sources=1,skippedIndexers=[],results=[full,bare],profile='Good',
                clients=[dict(id='c',name='Downloader',protocol='usenet')]))
        if path=='movies/f1/search':
            return route.fulfill(json=dict(found=True,release=bare,profile='Good',confirmToken='t',
                decision='Web 2160p ranks above Web 1080p in Good. That outweighs its low estimated bitrate.',
                client=dict(name='Downloader'),skippedIndexers=[]))
        return route.fallback()
    page.route('**/api/v1/**',mock)
    try:
        for width,height in ((1280,900),(375,812)):
            page.set_viewport_size(dict(width=width,height=height))
            page.goto('http://127.0.0.1:43337/?qa=notes'+str(width)+'#/movies')
            page.get_by_role('button',name='Find releases for North Harbor').click()
            dialog=page.locator('dialog.release-dialog')
            rows=dialog.locator('.release-item')
            rows.first.wait_for()
            assert not rows.nth(0).locator('.release-notes').count()
            assert rows.nth(0).get_by_text('Bitrate unknown').is_visible()
            assert rows.nth(1).locator('.release-notes li').count()==2
            assert rows.nth(1).get_by_text('≈ 2.7 Mbps').is_visible()
            assert rows.nth(1).get_by_text('Match',exact=False).first.is_visible()
            check_width(page)
            dialog.get_by_role('button',name='Best match',exact=True).click()
            dialog.get_by_role('button',name='Preview best match').click()
            proposal=dialog.locator('.best-proposal')
            proposal.locator('.release-notes').wait_for()
            assert proposal.locator('.release-notes li').count()==2
            why=proposal.locator('.release-decision')
            assert why.inner_text()=='Why this one Web 2160p ranks above Web 1080p in Good. That outweighs its low estimated bitrate.'
            assert why.is_visible() and why.evaluate('e=>e.scrollWidth<=e.clientWidth')
            check_width(page)
            page.keyboard.press('Escape')
            dialog.wait_for(state='detached')
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)
