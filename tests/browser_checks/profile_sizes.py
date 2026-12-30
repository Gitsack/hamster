from browser_helpers import check_width

def check_profile_sizes(page):
    """Minimum sizes are optional, saved by resolution and readable on a phone."""
    original=page.viewport_size
    profile=dict(id='p1',name='Good',mediaType='movies',cutoff=1,upgradeAllowed=True,maxSizeMb=25000,
                 minSizeMb=None,minSizesMb={'1080p':4000},
                 items=[dict(id=5,name='Web 1080p',allowed=True)])
    music=dict(profile,id='p2',name='Lossless',mediaType='music',minSizesMb={})
    saved=[]
    def mock(route):
        if route.request.method=='PUT':
            saved.append(route.request.post_data_json)
            return route.fulfill(json=dict(id='p1'))
        return route.fulfill(json=[profile,music])
    def writable(route): route.fulfill(json=dict(writable=True,jobs=False,media=['movies','music']))
    page.route('**/api/v1/capabilities',writable)
    page.route('**/api/v1/qualityprofiles**',mock)
    try:
        for width,height in ((1280,900),(375,812)):
            page.set_viewport_size(dict(width=width,height=height))
            page.goto('http://127.0.0.1:43337/?qa=sizes'+str(width)+'#/tools/quality')
            page.locator('.setting-row',has_text='Good').click()
            sizes=page.get_by_role('group',name='Smallest size in MB (optional)')
            assert sizes.get_by_label('1080p').input_value()=='4000'
            assert sizes.get_by_label('2160p').input_value()==''
            sizes.get_by_label('1080p').fill('')
            sizes.get_by_label('2160p').fill('9000')
            check_width(page)
            page.get_by_role('button',name='Save').click()
            page.locator('dialog .setting-edit').wait_for(state='detached')
            assert saved.pop()['minSizesMb']=={'2160p':9000,'1080p':None,'720p':None,'480p':None}
        # Music has no resolution, and its editor leaves saved sizes alone.
        page.locator('.setting-row',has_text='Lossless').click()
        assert not page.get_by_role('group',name='Smallest size in MB (optional)').count()
        page.get_by_role('button',name='Save').click()
        page.locator('dialog .setting-edit').wait_for(state='detached')
        assert 'minSizesMb' not in saved.pop()
    finally:
        page.unroute('**/api/v1/qualityprofiles**',mock)
        page.unroute('**/api/v1/capabilities',writable)
        page.set_viewport_size(original)
