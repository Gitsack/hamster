from browser_helpers import check_width

def check_edit_item(page):
    # Route-mocked: the smoke server is read-only and has a single library folder.
    original=page.viewport_size
    saved=[]
    previews=[]
    current=dict(qualityProfileId='hd',rootFolderId='main',rootFolderPath='/media/movies',
        monitored=False,mediaType='movies',files=2,bytes=6*1024**3)
    def settings(route):
        request=route.request
        if request.method=='PUT':
            saved.append(request.post_data_json)
            return route.fulfill(json=dict(current,moved=2,kept=[]))
        if 'rootFolderId=' in request.url:
            previews.append(request.url.split('rootFolderId=')[1])
            return route.fulfill(json=dict(current,move=dict(rootFolderId='uhd',
                to='/media/movies-4k',files=2,bytes=6*1024**3,present=0,missing=0,conflicts=[])))
        route.fulfill(json=current)
    handlers={
        'capabilities':lambda r:r.fulfill(json=dict(writable=True,jobs=False,media=['movies','tv','music','books'])),
        'movies/*/settings*':settings,
        'rootfolders':lambda r:r.fulfill(json=[
            dict(id='main',name='Movies',path='/media/movies',mediaType='movies'),
            dict(id='uhd',name='Movies 4K',path='/media/movies-4k',mediaType='movies'),
            dict(id='tv',name='TV',path='/media/tv',mediaType='tv')]),
        'qualityprofiles':lambda r:r.fulfill(json=[
            dict(id='hd',name='HD',mediaType='movies'),dict(id='uhd',name='Ultra HD',mediaType='movies'),
            dict(id='tvhd',name='TV HD',mediaType='tv')]),
    }
    for path,handler in handlers.items():
        page.route('**/api/v1/'+path, handler)
    try:
        page.set_viewport_size(dict(width=390,height=844))
        page.goto('http://127.0.0.1:43337/?qa=edit#/movies')
        page.locator('.movie').first.click()
        dialog=page.locator('dialog.edit-item')
        def open_edit():
            page.get_by_role('button',name='More actions',exact=True).click()
            page.locator('.item-tools').get_by_role('button',name='Edit',exact=True).click()
            dialog.get_by_label('Library folder').wait_for()
        for keep in (False,True):
            open_edit()
            folders=dialog.get_by_label('Library folder')
            # Only folders and profiles for this media type are offered.
            assert folders.locator('option').all_text_contents()==['Movies','Movies 4K']
            assert dialog.get_by_label('Quality profile').locator('option').all_text_contents()==['HD','Ultra HD']
            check_width(page)
            dialog.get_by_label('Quality profile').select_option(label='Ultra HD')
            folders.select_option(label='Movies 4K')
            dialog.get_by_role('button',name='Save',exact=True).click()
            dialog.get_by_role('heading',name='Move 2 files (6.00 GiB)?').wait_for()
            assert len(saved)==(1 if keep else 0),'asks before saving'
            assert previews[-1]=='uhd'
            dialog.get_by_text('Hamster looks for every file under').wait_for()
            check_width(page)
            choice='Keep files where they are' if keep else 'Move files'
            dialog.get_by_role('button',name=choice,exact=True).click()
            dialog.wait_for(state='detached')
            assert saved[-1]==dict(qualityProfileId='uhd',rootFolderId='uhd',moveFiles=not keep),saved
        assert len(saved)==2
        # A plain save without a folder change never asks.
        open_edit()
        dialog.get_by_role('checkbox',name='Follow').check()
        dialog.get_by_role('button',name='Save',exact=True).click()
        dialog.wait_for(state='detached')
        assert saved[-1]==dict(monitored=True),saved
    finally:
        for path,handler in handlers.items():
            page.unroute('**/api/v1/'+path,handler)
        page.set_viewport_size(original)
