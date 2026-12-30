from browser_helpers import check_width

def check_file_quality(page):
    """A file shows its recorded quality and the name that stated it, on both sizes."""
    original=page.viewport_size
    release='North.Harbor.2026.1080p.WEB-DL.DDP5.1.H.264-A.Rather.Long.Group.Name'
    id='00000000-0000-0000-0000-0000000000f1'
    film=dict(id=id,title='North Harbor',year=2026,hasFile=True,
              movieFile=dict(id='m1',path='North Harbor (2026)/North Harbor (2026).mkv',size='2400000000',quality='Web 1080p'))
    links=[dict(id='m1',path=film['movieFile']['path'],size=2400000000,quality='Web 1080p',
                origin=dict({'from':'release'},name=release,source='WEB',resolution='1080p')),
           dict(id='m2',path='North Harbor (2026)/bare.mkv',size=1200000000,quality='1080p',
                origin=dict({'from':'file'},name='North.Harbor.2026.1080p.mkv',source=None,resolution='1080p')),
           dict(id='m3',path='North Harbor (2026)/older.mkv',size=1200000000,quality=None,origin=None)]
    def mock(route):
        path=route.request.url.split('/api/v1/')[1].split('?')[0]
        if path=='movies': return route.fulfill(json=[film])
        if path=='movies/'+id: return route.fulfill(json=film)
        if path=='files/links/movies/'+id: return route.fulfill(json=links)
        return route.fallback()
    page.route('**/api/v1/**',mock)
    try:
        for width,height in ((1280,900),(375,812)):
            page.set_viewport_size(dict(width=width,height=height))
            page.goto('http://127.0.0.1:43337/?qa=quality'+str(width)+'#/movies/'+id)
            page.locator('.file-section summary').filter(has_text='Files').click()
            rows=page.locator('.file-content .media-links .file-row')
            rows.nth(2).wait_for()
            assert rows.nth(0).get_by_text('Web 1080p',exact=True).is_visible()
            assert rows.nth(0).get_by_text('Read from the release name, not measured').is_visible()
            name=rows.nth(0).get_by_text(release,exact=True)
            assert name.evaluate('e=>e.scrollWidth<=e.clientWidth+1 || getComputedStyle(e).display==="inline"')
            assert rows.nth(1).get_by_text('Source not stated').is_visible()
            assert rows.nth(1).get_by_text('Read from the original file name, not measured').is_visible()
            assert not rows.nth(2).locator('.file-quality').count()
            check_width(page)
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)
