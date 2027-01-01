def check_tool_pages(page):
    # The smoke server has no download folder, which Imports opens on.
    page.route('**/api/v1/files/browse-completed*',lambda route:route.fulfill(
        json=dict(importing=[],entries=[],truncated=False,skipped=0)))
    page.route('**/api/v1/settings/watch-providers?*',lambda route:route.fulfill(json={'providers':[]}))
    for slug in ('overview','watchlist','requests','for-you','calendar','discover','releases','activity',
                 'activity/history','imports','review','tags','lists','settings','media',
                 'download-clients','users','quality','indexers','discovery','formats','naming',
                 'playback','versions','connections','prowlarr','integrations','system','account',
                 'missing','automation','storage'):
        page.goto('http://127.0.0.1:43337/#/tools/'+slug)
        page.wait_for_function("document.querySelector('.ws-body') && !document.querySelector('.ws-body').innerText.includes('Loading…')")
        page.wait_for_load_state('networkidle')
        assert page.locator('.ws-body').inner_text().strip(), slug
        assert page.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1'),slug
