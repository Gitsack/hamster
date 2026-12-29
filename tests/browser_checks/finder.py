def check_finder(page):
    """Library search from anywhere: fields, title details, phones and member accounts."""
    original, start = page.viewport_size, page.url
    box=page.get_by_role('combobox',name='Search Hamster')
    groups=page.locator('.finder-group')
    def titles(route):
        page.wait_for_timeout(400)
        route.fulfill(json=[dict(section='movies',id='00000000-0000-0000-0000-000000000009',
            title='Downloads of Summer',kind='music_video',hasFile=False,partial=False,requested=True)])
    def member(route):
        route.fulfill(json={**route.fetch().json(),'isAdmin':False})
    try:
        page.goto('http://127.0.0.1:43337/#/movies')
        page.locator('.movie').first.wait_for()
        for width in (320,390,1280):
            page.set_viewport_size(dict(width=width,height=844))
            trigger=page.get_by_role('button',name='Search Hamster')
            assert trigger.is_visible(), width
            assert page.evaluate('document.body.scrollWidth <= window.innerWidth'), width
        page.set_viewport_size(dict(width=390,height=844))
        # The shortcut works while typing in a field, and opens the title's details.
        page.get_by_label('Search movies').press('Control+k')
        box.fill('Silver')
        page.get_by_role('option',name='Silver River Movie · 2022 Available').wait_for()
        box.press('Enter')
        page.locator('dialog h3').get_by_text('Silver River',exact=True).wait_for()
        # Details are a page: jump straight from one title to another.
        page.keyboard.press('Control+k')
        box.fill('Skyline')
        page.get_by_role('option',name='Skyline TV show Missing').wait_for()
        box.press('Enter')
        page.locator('dialog h3').get_by_text('Skyline',exact=True).wait_for()
        assert page.locator('dialog[open]').count()==1
        page.keyboard.press('Escape')
        page.locator('dialog[open]').wait_for(state='detached')
        # Other dialogs may hold unsaved work, so the shortcut leaves them alone.
        page.goto('http://127.0.0.1:43337/#/movies')
        page.get_by_role('button',name='Scan preview').click()
        page.get_by_text('Run preview',exact=True).wait_for()
        page.keyboard.press('Control+k')
        assert not box.count()
        page.keyboard.press('Escape')
        page.route('**/api/v1/finder?q=downloads',titles)
        page.keyboard.press('Control+k')
        box.fill('downloads')
        # Titles arrive above the pages without moving the highlighted result.
        box.press('ArrowDown')
        chosen=page.locator('.settings-finder [aria-selected=true] .finder-name').inner_text()
        page.get_by_role('option',name='Downloads of Summer Music video Requested').wait_for()
        assert page.locator('.settings-finder [aria-selected=true] .finder-name').inner_text()==chosen
        assert groups.all_inner_texts()[:3]==['Library','Pages','Settings'], groups.all_inner_texts()
        page.keyboard.press('Escape')
        page.route('**/api/v1/me',member)
        page.goto('http://127.0.0.1:43337/?qa=member#/movies')
        page.locator('.movie').first.wait_for()
        page.keyboard.press('Control+k')
        page.get_by_role('option',name='Profile',exact=True).wait_for()
        assert groups.all_inner_texts()==['Pages']
        box.fill('downloads')
        page.get_by_role('option',name='Downloads of Summer').wait_for()
        # This server is read-only, so members can look titles up but not request them.
        page.get_by_role('option',name='Album search · downloads').wait_for()
        assert groups.all_inner_texts()==['Library','Pages','Beyond your library'],groups.all_inner_texts()
        page.keyboard.press('Escape')
    finally:
        page.unroute('**/api/v1/finder?q=downloads',titles)
        page.unroute('**/api/v1/me',member)
        page.set_viewport_size(original)
        page.goto(start)
        page.locator('.movie').first.wait_for()
