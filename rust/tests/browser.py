"""Optional Chromium pass run inside smoke.mjs before it removes the fixtures."""
import os
from playwright.sync_api import sync_playwright

def check_deck(page):
    """Use local provider/player fixtures. Never write to the read-only server."""
    decisions = []
    cards = [
        dict(key=f'movie:{i}', externalId=str(i), mediaType='movie', title=f'Pick {i}')
        for i in range(1, 4)
    ]
    def feed(route):
        route.fulfill(json={'mode':'for-you', 'cards':cards[len(decisions):]})
    def decide(route):
        decisions.append(route.request.post_data_json)
        route.fulfill(json={})
    def player(route):
        route.fulfill(content_type='text/html', body="""<script>
            window.onmessage = ({data}) => {
              if (JSON.parse(data).event === 'listening') {
                parent.postMessage(JSON.stringify({event:'onReady'}),'*')
                const event = location.pathname.endsWith('fixture1') ? 'onStateChange' : 'onError'
                parent.postMessage(JSON.stringify({event, info:1}),'*')
              }
            }
        </script>""")
    page.route('**/api/v1/capabilities', lambda r: r.fulfill(json={
        'writable':True, 'jobs':False, 'media':['movies']}))
    page.route('**/api/v1/for-you', feed)
    page.route('**/api/v1/for-you/request', decide)
    page.route('**/api/v1/for-you/feedback', decide)
    page.route('**/api/v1/for-you/extras/movie/*', lambda r: r.fulfill(json={
        'cast':[{'name':'Example actor'}], 'key':'fixture'+r.request.url[-1]}))
    page.route('**/api/v1/watch-providers/links?*', lambda r: r.fulfill(json={'links':[]}))
    page.route('https://www.youtube-nocookie.com/**', player)
    page.goto('http://127.0.0.1:43337/dashboard')
    page.get_by_text('Start matching').wait_for()
    assert not page.locator('.home input[type=search], .home select, iframe').count()
    page.get_by_text('Start matching').click()
    page.locator('iframe[style*="opacity: 1"]').wait_for()
    page.get_by_text('Example actor').wait_for()
    def drag(back=False):
        box = page.locator('.match-body').bounding_box()
        x,y = box['x'] + box['width']*.75, box['y'] + 35
        page.mouse.move(x, y)
        page.mouse.down()
        page.mouse.move(x-180, y)
        # Once armed, a thumb arc across the player should keep its verdict.
        page.mouse.move(x-180, y-190, steps=5)
        page.locator('.deck-stamp[data-armed=true]').wait_for()
        if back:
            page.mouse.move(x-15, y)
        page.mouse.up()
    drag(back=True)
    page.wait_for_timeout(300)
    assert not decisions
    drag()
    page.keyboard.press('ArrowRight')
    page.get_by_text('Watch on YouTube',exact=False).wait_for()
    assert len(decisions)==1 and decisions[0]['action']=='skipped'
    page.keyboard.press('ArrowRight')
    page.get_by_text('Pick 3',exact=True).wait_for()
    assert len(decisions)==2 and decisions[1]['externalId']=='2'
    assert page.evaluate('document.body.scrollWidth <= window.innerWidth')


with sync_playwright() as pw:
    browser=pw.chromium.launch(executable_path=os.getenv('CHROMIUM_PATH'))
    p=browser.new_page(viewport={'width':390,'height':844})
    p.set_default_timeout(12000)
    errors=[]
    p.on('pageerror', lambda e: errors.append(str(e)))
    p.on('response', lambda r: errors.append((r.url,r.status)) if r.status>=400 and not r.url.endswith('/me') else None)
    p.goto('http://127.0.0.1:43337/')
    p.locator('[name=email]').fill(os.environ['TEST_EMAIL'])
    p.locator('[name=password]').fill(os.environ['TEST_PASSWORD'])
    p.locator('form .primary').click()
    p.get_by_label('Library overview').wait_for()
    p.get_by_label('Recently imported').wait_for()
    assert not p.locator('.home input[type=search], .home select').count()
    assert not p.evaluate(r'''performance.getEntriesByType("resource").some(r=>
        /\/api\/v1\/(movies|tvshows|albums|artists|books|authors)(\?|$)/.test(r.name))''')
    p.get_by_role('button',name='Open navigation').click()
    p.locator('.nav-drawer').get_by_role('link', name='Movies', exact=True).click()
    p.locator('.movie').first.click()
    p.get_by_text('Silver.River.2022.1080p.mkv',exact=True).wait_for()
    p.keyboard.press('Escape')
    p.get_by_text('Scan preview',exact=True).first.click()
    p.get_by_text('Run preview',exact=True).click()
    p.get_by_text('Silver River 2022',exact=True).wait_for()
    p.keyboard.press('Escape')
    p.get_by_label('List view').click()
    p.get_by_label('Search movies').fill('zzzz')
    p.get_by_text('No matching movies').wait_for()
    p.get_by_text('Clear filters').click()
    p.locator('.movie').first.wait_for()
    def section(name):
        toggle = p.get_by_role('button',name='Open navigation')
        if toggle.is_visible():
            toggle.click()
        p.get_by_role('link', name=name, exact=True).click()
        assert not p.locator('.nav-drawer').is_visible()
        p.locator('.movie').first.wait_for()
    def check_detail(title):
        p.locator('dialog h3').get_by_text(title,exact=True).wait_for()
        assert p.evaluate('document.body.scrollWidth <= window.innerWidth')
    section('TV shows')
    p.locator('.movie').first.click()
    check_detail('Skyline')
    p.locator('dialog .entry').filter(has_text='Pilot').wait_for()
    p.keyboard.press('Escape')
    for category, title, creator, sub, track in [('Music','Coastline','Daybreak','Artists','Open Sea'),('Books','The Orchard','Eli Cole','Authors',None)]:
        section(category)
        p.locator('input[type=search]').fill(creator)
        p.locator('.movie').first.click()
        check_detail(title)
        if track: p.locator('dialog .entry').filter(has_text=track).wait_for()
        p.locator('dialog .byline').click()
        check_detail(creator)
        p.locator('dialog .entry').filter(has_text=title).click()
        check_detail(title)
        p.go_back()
        check_detail(creator)
        p.keyboard.press('Escape')
        p.locator('dialog[open]').wait_for(state='detached')
        p.locator('main h1').get_by_text(sub,exact=True).wait_for()
        p.locator('.movie').first.wait_for()
        p.set_viewport_size({'width':1280,'height':845})
    section('Movies')
    p.reload()
    p.locator('.movie').first.wait_for()
    p.get_by_role('button', name='Hide sidebar').click()
    p.reload()
    p.get_by_role('button', name='Show sidebar').click()
    sidebar = p.locator('.desktop-sidebar')
    links = sidebar.locator('a[href^="#/tools/"]').all()
    assert len(links) == 23
    for link in links:
        if not link.is_visible():
            sidebar.locator('summary').click()
        link.click()
        p.locator('.ws-body').wait_for()
        p.wait_for_function("!document.querySelector('.ws-body').innerText.includes('Loading…')")
        p.wait_for_load_state("networkidle")
        assert p.locator('.ws-body').inner_text().strip(), link.inner_text()
        assert p.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1')
    p.set_viewport_size({'width':390,'height':844})
    check_deck(p)
    p.get_by_role('button', name='Open navigation').click()
    p.keyboard.press('Escape')
    p.locator('.nav-drawer').wait_for(state='hidden')
    p.get_by_role('button', name='Open navigation').click()
    assert not errors,errors
    p.get_by_role('button', name='Sign out', exact=False).click()
    p.locator('[name=email]').wait_for()
    print('Browser smoke passed')
    browser.close()
