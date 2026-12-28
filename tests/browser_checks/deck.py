def check_deck(page):
    """Use local provider/player fixtures. Never write to the read-only server."""
    page.set_viewport_size({'width':390,'height':844})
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
    assert not page.locator('.home input[type=search], .home select:not(.home-tonight select), iframe').count()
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
    page.get_by_role('button',name='Retry trailer').wait_for()
    assert len(decisions)==1 and decisions[0]['action']=='skipped'
    page.keyboard.press('ArrowRight')
    page.get_by_text('Pick 3',exact=True).wait_for()
    assert len(decisions)==2 and decisions[1]['externalId']=='2'
    assert page.evaluate('document.body.scrollWidth <= window.innerWidth')
