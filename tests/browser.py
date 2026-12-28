"""Optional Chromium pass run inside smoke.mjs before it removes the fixtures."""
import base64
import io
import json
import os
import re
import subprocess
import threading
import time
import wave
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse
from playwright.sync_api import sync_playwright

# smoke.mjs points HAMSTER_TMDB_URL here. Answers take a little while, like
# the real service, so a page that fans out lookups keeps them in flight.
tmdb_calls=[]
class Tmdb(BaseHTTPRequestHandler):
    def do_GET(self):
        path=self.path.split('?')[0]
        tmdb_calls.append(path)
        time.sleep(0.15)
        if path.endswith('/watch/providers'):
            body={'results':{}}
        elif re.fullmatch(r'/3/(movie|tv)/\d+',path):
            n=int(path.rsplit('/',1)[1])
            body={'id':n,'title':f'Mock film {n}','name':f'Mock show {n}','overview':'From the mock.',
                  'genres':[],'credits':{'cast':[]},'videos':{'results':[]},'seasons':[]}
        else:
            tv='/tv' in path
            body={'page':1,'total_pages':1,'results':[dict(id=9000+i,vote_average=7,genre_ids=[18],
                  **({'name':f'Mock show {i}','first_air_date':'2024-01-01'} if tv else
                     {'title':f'Mock film {i}','release_date':'2024-01-01'})) for i in range(1,13)]}
        data=json.dumps(body).encode()
        self.send_response(200)
        self.send_header('Content-Type','application/json')
        self.send_header('Content-Length',str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def handle(self):
        try:
            super().handle()
        except (BrokenPipeError,ConnectionResetError):
            pass  # The browser moved on and aborted the lookup.
    def log_message(self,*args):
        pass
tmdb=ThreadingHTTPServer(('127.0.0.1',43338),Tmdb)
threading.Thread(target=tmdb.serve_forever,daemon=True).start()

def check_browse_without_rate_limits(page):
    """Normal browsing must never trip Hamster's own limits (HTTP 429)."""
    statuses=[]
    def record(r):
        if '/api/v1/' in r.url:
            statuses.append((r.status,r.url))
    page.on('response',record)
    page.goto('http://127.0.0.1:43337/#/tools/discover/movies')
    page.get_by_role('button',name='Mock film 1 · 2024').first.wait_for()
    for title in ('Mock film 2 · 2024','Mock film 3 · 2024','Mock film 4 · 2024'):
        page.get_by_role('button',name=title).first.click()
        page.locator('dialog[open]').wait_for()
        page.keyboard.press('Escape')
        page.locator('dialog[open]').wait_for(state='detached')
    page.goto('http://127.0.0.1:43337/#/tools/discover/tvshows')
    page.get_by_role('button',name='Mock show 1 · 2024').first.wait_for()
    page.go_back()
    page.get_by_role('button',name='Mock film 1 · 2024').first.wait_for()
    page.wait_for_load_state('networkidle')
    page.remove_listener('response',record)
    assert tmdb_calls,'browse session never reached the TMDB mock'
    limited=[url for status,url in statuses if status==429]
    assert not limited,limited
    # Deterministic burst: a grid of cards asks where to watch a dozen titles at
    # once, more than there are provider slots. Every request must still succeed.
    before=len(tmdb_calls)
    burst=page.evaluate("""() => Promise.all(Array.from({length: 12}, (_, i) =>
        fetch('/api/v1/watch-providers/links?type=movie&tmdbId=' + (9101 + i) + '&title=Burst',
              {credentials: 'same-origin'}).then(r => r.status)))""")
    assert burst==[200]*12,burst
    assert len(tmdb_calls)-before>=12,'burst did not reach the TMDB mock'
    print(f'Browse session: {len(statuses)} API responses, {len(tmdb_calls)} TMDB lookups, '
          f'12 concurrent watch lookups, no 429')

def check_width(page):
    widths = page.locator('dialog[open]').evaluate_all('ds => ds.map(d => [d.clientWidth,d.scrollWidth])')
    assert widths and all(a >= b for a,b in widths), widths

def check_discovery(page):
    from urllib.parse import parse_qs, urlsplit

    requests=[]
    def record(req):
        if any(path in req.url for path in ('/qualityprofiles','/rootfolders','/indexers/search','/queue/grab')):
            requests.append(req.url)
    page.on('request',record)
    page.route('**/api/v1/capabilities',lambda r:r.fulfill(json={
        'writable':True,'jobs':False,'media':['movies','tv']}))
    page.route('**/api/v1/for-you',lambda r:r.fulfill(json={'cards':[
        dict(mediaType='movie',externalId='414',title='Winter Song',year=2020)]}))
    page.route('**/api/v1/for-you/extras/movie/*',lambda r:r.fulfill(json={
        'key':'fixture1','runtime':109,'genres':['Drama'],'cast':[dict(id=100+i,name=f'Actor {i}') for i in range(8)],
        'collection':dict(id=12,name='Test collection')}))
    page.route('**/api/v1/for-you/extras/movie/707',lambda r:r.fulfill(json={
        'key':None,'cast':[],'overview':'A familiar face.'}))
    page.route('**/api/v1/watch-providers/links?*',lambda r:r.fulfill(json={'links':[]}))
    page.route('**/api/v1/watch-providers/batch',lambda r:r.fulfill(json={'providers':{}}))
    page.route('**/api/v1/discovery/search?*',lambda r:r.fulfill(json=[
        dict(title='Long Way Home',year=2024,providerId='154',overview='A trip across the ocean.')]))
    writes=[]
    def save(route):
        writes.append((route.request.method, route.request.post_data_json['title']))
        if route.request.url.endswith('/414'):
            route.fulfill(status=409,json={'error':'Already requested.'})
        else:
            route.fulfill(status=204)
    page.route('**/api/v1/watchlist/movie/*',save)
    titles={}
    def discover(route):
        url=urlsplit(route.request.url)
        params=parse_qs(url.query)
        category=params['category'][0]
        number=int(params['page'][0])
        media='Show' if '/tvshows/' in url.path else 'Movie'
        if category=='genre':
            category=f"{params['genreId'][0]} {params['sortBy'][0]}"
        title=f'{media} {category} {number}'
        tmdb_id=titles.setdefault(title,500+len(titles))
        results=[dict(tmdbId=tmdb_id,title=title,year=2025)]
        if category=='popular' and number==1:
            results.append(dict(tmdbId=707,title='Already here',libraryId='local'))
        route.fulfill(json=dict(page=number,totalPages=2 if category=='popular' else 1,
                                results=results))
    page.route('**/api/v1/movies/discover?*',discover)
    page.route('**/api/v1/tvshows/discover?*',discover)
    page.route('**/api/v1/recommendations/*',lambda r:r.fulfill(json={'lanes':[]}))
    page.goto('http://127.0.0.1:43337/search')
    for category in ('popular','now_playing','trending','top_rated','recommendations'):
        page.get_by_role('button',name=f'Movie {category} 1 · 2025',exact=True).wait_for()
    page.route('**/api/v1/explore/collection/movie/12',lambda r:r.fulfill(json={
        'name':'Test collection','results':[dict(tmdbId=120,title='On disk',hasFile=True),
                                            dict(tmdbId=121,title='Missing sequel',hasFile=False)]}))
    page.route('**/api/v1/explore/person/movie/100',lambda r:r.fulfill(json={
        'name':'Actor 0','results':[dict(tmdbId=122,title='Another film')]}))
    page.get_by_role('button',name='Filters',exact=True).click()
    page.get_by_label('Release year').fill('2025')
    page.get_by_label('Max. runtime').fill('120')
    page.get_by_role('button',name='Show results').click()
    page.get_by_role('button',name='Movie filtered 1 · 2025',exact=True).wait_for()
    assert 'year=2025' in page.url and 'maxRuntime=120' in page.url
    page.get_by_role('button',name='Save search',exact=True).click()
    page.get_by_label('Search name').fill('Under two hours')
    page.get_by_role('button',name='Save on this device').click()
    page.get_by_role('link',name='Back to Explore').click()
    page.get_by_role('link',name='Under two hours').click()
    page.get_by_role('button',name='Surprise me').click()
    page.get_by_role('link',name='Test collection').click()
    page.get_by_role('button',name='Missing only').click()
    assert page.locator('.explore-grid .poster-open').count()==1
    page.get_by_role('button',name='Missing sequel',exact=True).click()
    page.get_by_role('link',name='Actor 0',exact=True).click()
    page.get_by_role('button',name='Another film',exact=True).wait_for()
    page.get_by_role('link',name='Back to Explore').click()
    page.get_by_role('link',name='See all popular movies').click()
    grid=page.locator('.explore-grid')
    first=grid.get_by_role('button',name='Movie popular 1 · 2025',exact=True)
    first.wait_for()
    library=grid.get_by_role('button',name='Already here · In library',exact=True)
    library.wait_for()
    hide=page.get_by_role('button',name='Hide library titles')
    hide.click()
    assert not library.count()
    hide.click()
    first.click()
    page.get_by_role('button',name='Next title').click()
    page.locator('dialog h3').get_by_text('Already here').wait_for()
    page.keyboard.press('ArrowLeft')
    page.locator('dialog h3').get_by_text('Movie popular 1').wait_for()
    page.keyboard.press('Escape')
    assert first.evaluate('el => document.activeElement === el')
    assert not writes
    library.hover()
    grid.get_by_role('button',name='Preview trailer',exact=True).nth(1).click()
    page.get_by_text('No trailer available.',exact=True).wait_for()
    page.get_by_role('button',name='View details',exact=True).click()
    page.locator('dialog h3').get_by_text('Already here').wait_for()
    page.keyboard.press('Escape')
    more=page.get_by_role('button',name='Show more',exact=True)
    more.click()
    grid.get_by_role('button',name='Movie popular 2 · 2025',exact=True).wait_for()
    assert first.is_visible()
    assert not more.count()
    grid.get_by_role('button',name='Movie popular 2 · 2025',exact=True).click()
    page.get_by_role('button',name='Save to watchlist',exact=True).click()
    page.get_by_role('button',name='Saved to watchlist',exact=True).wait_for()
    page.keyboard.press('Escape')
    page.get_by_role('link',name='Back to Explore').click()
    page.get_by_role('link',name='Comedy',exact=True).click()
    grid.get_by_role('button',name='Movie 35 popularity.desc 1 · 2025',exact=True).wait_for()
    page.get_by_label('Sort suggestions').select_option(label='Top rated')
    grid.get_by_role('button',name='Movie 35 vote_average.desc 1 · 2025',exact=True).wait_for()
    sources=page.get_by_role('group',name='Search source')
    sources.get_by_role('button',name='TV shows').click()
    page.get_by_role('button',name='Show on_the_air 1 · 2025',exact=True).wait_for()
    sources.get_by_role('button',name='Movies').click()
    page.get_by_role('button',name='Movie popular 1 · 2025',exact=True).wait_for()
    page.get_by_role('button',name='Winter Song · 2020',exact=True).click()
    page.locator('dialog h3').get_by_text('Winter Song').wait_for()
    page.keyboard.press('Escape')
    page.get_by_role('button',name='Winter Song · 2020',exact=True).hover()
    page.get_by_role('button',name='Save Winter Song',exact=True).click()
    page.get_by_role('alert').filter(has_text='Already requested.').wait_for()
    page.get_by_role('button',name='Dismiss notice').click()
    page.get_by_role('button',name='Movie popular 1 · 2025',exact=True).hover()
    page.get_by_role('button',name='Save Movie popular 1',exact=True).click()
    page.get_by_role('button',name='Movie popular 1 · 2025 · Saved',exact=True).wait_for()
    assert writes==[('PUT','Movie popular 2'),('PUT','Winter Song'),('PUT','Movie popular 1')],writes
    page.get_by_label('Search catalog').fill('Long way')
    page.get_by_label('Search catalog').press('Enter')
    page.locator('.discover-result').click()
    page.locator('dialog .synopsis').get_by_text('A trip across the ocean.').wait_for()
    page.get_by_role('button',name='Trailer').wait_for()
    assert not page.locator('.discover-add,.release-dialog,iframe').count()
    assert not requests,requests
    check_width(page)
    page.route('https://www.youtube-nocookie.com/**',lambda r:r.fulfill(content_type='text/html',body='<body>Trailer</body>'))
    page.get_by_role('button',name='Trailer',exact=True).click()
    frame=page.locator('.trailer-player iframe')
    frame.wait_for()
    assert frame.evaluate('el=>Math.abs(el.clientWidth/el.clientHeight-16/9)<0.02')
    assert not page.locator('a[href*="youtube.com/watch"]').count()
    check_width(page)
    page.get_by_role('button',name='Close trailer').click()
    frame.wait_for(state='detached')
    page.unroute('https://www.youtube-nocookie.com/**')
    page.get_by_label('Next cast').click()
    page.wait_for_function("document.querySelector('.detail-cast ul').scrollLeft>0")
    check_width(page)
    page.get_by_role('button',name='Download options').click()
    assert page.get_by_label('Release name').input_value() == 'Long Way Home 2024'
    page.wait_for_function("!document.querySelector('dialog.release-dialog [role=status]')")
    assert [u for u in requests if '/indexers/search' not in u]==[],requests
    check_width(page)
    page.get_by_label('Close releases').click()
    page.route('**/api/v1/rootfolders',lambda r:r.fulfill(json=[
        dict(id='films',name='Films',mediaType='movies'),dict(id='shows',name='Shows',mediaType='tv')]))
    page.route('**/api/v1/qualityprofiles',lambda r:r.fulfill(json=[]))
    additions=[]
    def add(route):
        additions.append(route.request.post_data_json)
        route.fulfill(json=dict(id='new'))
    page.route('**/api/v1/discovery',add)
    page.get_by_role('button',name='Add to library').click()
    form=page.locator('dialog.discover-add')
    form.get_by_label('Library folder').wait_for()
    assert not form.locator('select,input[name=title]').count()
    assert form.get_by_label('Library folder').inner_text()=='Films'
    assert not form.get_by_label('Year (optional)').is_visible()
    check_width(page)
    page.get_by_label('Close library options').click()
    assert not additions
    # With profiles, the dialog preselects what the server would apply and offers no "None".
    page.unroute('**/api/v1/qualityprofiles')
    page.route('**/api/v1/qualityprofiles',lambda r:r.fulfill(json=[
        dict(id='any',name='Any',mediaType=None),dict(id='hd',name='HD-1080p',mediaType='movies'),
        dict(id='uhd',name='Ultra-HD',mediaType='movies'),dict(id='series',name='Series',mediaType='tv')]))
    page.route('**/api/v1/qualityprofiles/defaults',lambda r:r.fulfill(json=dict(movies='uhd',tv='series')))
    page.get_by_role('button',name='Add to library').click()
    profile=form.get_by_label('Quality profile')
    profile.wait_for()
    assert profile.input_value()=='uhd'
    assert profile.locator('option').evaluate_all('os=>os.map(o=>o.value)')==['any','hd','uhd']
    check_width(page)
    form.locator('summary').click()
    form.get_by_label('Year (optional)').fill('2025')
    form.get_by_role('button',name='Add to library').click()
    form.wait_for(state='detached')
    assert len(additions)==1 and additions[0]['title']=='Long Way Home'
    assert additions[0]['year']==2025 and additions[0]['rootFolderId']=='films'
    assert additions[0]['qualityProfileId']=='uhd',additions
    page.unroute('**/api/v1/qualityprofiles/defaults')
    for path in ('discovery','rootfolders','qualityprofiles'):
        page.unroute('**/api/v1/'+path)
    assert page.get_by_label('Search catalog').input_value()=='Long way'
    page.locator('.discover-result').wait_for()
    page.remove_listener('request',record)
    for pat in ('capabilities','for-you','for-you/extras/movie/*','for-you/extras/movie/707','watch-providers/links?*',
                'watch-providers/batch','discovery/search?*','movies/discover?*',
                'tvshows/discover?*','recommendations/*','watchlist/movie/*'):
        page.unroute('**/api/v1/'+pat)

def check_setup(page):
    base = 'http://127.0.0.1:43337/'
    start = page.url
    counts = dict(folders=0, profiles=0, formats=0, lists=0, indexers=0, prowlarr=False, clients=0,
                  users=1, admins=1, targets=0, failedHooks=0, failedNotifications=0)
    state = dict(enabledMediaTypes=['movies', 'tv'], hasTmdbApiKey=False, counts=counts)
    page.route('**/api/v1/settings/overview', lambda r: r.fulfill(json=state))
    card = page.locator('.setup-checklist')
    forget = "Object.keys(localStorage).filter(k=>k.startsWith('setup.checklist.')).forEach(k=>localStorage.removeItem(k))"
    def dashboard():
        page.goto(base + '#/tools/account')
        with page.expect_response('**/api/v1/settings/overview'):
            page.goto(base + '#/')
        page.get_by_label('Library overview').wait_for()

    # A configured install never shows the checklist.
    complete = dict(counts, folders=2, profiles=1, indexers=1, clients=1)
    state.update(hasTmdbApiKey=True, counts=complete)
    page.evaluate(forget)
    dashboard()
    page.get_by_role('heading', name='Library', exact=True).wait_for()
    assert not card.count()

    # A fresh install lists every missing step with a link to the setting that fixes it.
    state.update(hasTmdbApiKey=False, counts=counts)
    dashboard()
    card.get_by_role('heading', name='Finish setup').wait_for()
    card.get_by_text('0 of 5 done').wait_for()
    links = card.locator('li a').evaluate_all('links => links.map(a => a.getAttribute("href"))')
    assert links == ['#/tools/media', '#/tools/media', '#/tools/quality', '#/tools/indexers',
                     '#/tools/download-clients', '#/tools/users'], links
    assert not page.get_by_text('No download client enabled').count()
    assert not card.get_by_role('button', name='Dismiss').count()
    assert page.evaluate('document.body.scrollWidth <= window.innerWidth')

    # Steps tick off as soon as the dashboard is shown again.
    state['counts'] = dict(counts, folders=1)
    card.get_by_role('link', name='Add a library folder').click()
    page.wait_for_url('**/#/tools/media')
    card.wait_for(state='detached')
    page.go_back()
    card.get_by_text('1 of 5 done').wait_for()
    assert card.locator('li[data-done=true]').all_inner_texts()[0].startswith('Add a library folder')

    # Finishing keeps a confirmation until the operator dismisses it.
    state.update(hasTmdbApiKey=True, counts=complete)
    dashboard()
    card.get_by_role('heading', name='Setup complete').wait_for()
    card.get_by_role('button', name='Dismiss').click()
    card.wait_for(state='detached')
    dashboard()
    page.get_by_role('heading', name='Library', exact=True).wait_for()
    assert not card.count()
    page.unroute('**/api/v1/settings/overview')

    # Empty screens explain themselves and offer one next step.
    page.route('**/api/v1/me/requests', lambda r: r.fulfill(json={'items': []}))
    page.goto(base + '#/tools/watchlist/requests')
    page.get_by_role('heading', name='No requests yet').wait_for()
    action = page.locator('.watch-blank a.empty-action')
    assert action.inner_text() == 'Find something to request'
    assert action.get_attribute('href') == '#/tools/discover'
    page.unroute('**/api/v1/me/requests')
    page.route('**/api/v1/calendar?*', lambda r: r.fulfill(json=[]))
    page.goto(base + '#/tools/calendar')
    page.get_by_text('Release dates for titles in your library appear here.').wait_for()
    assert page.locator('.calendar-empty a.empty-action').inner_text() == 'Find something to add'
    page.unroute('**/api/v1/calendar?*')
    page.evaluate(forget)
    page.goto(start)
    page.locator('.movie').first.wait_for()


def check_calendar(page):
    from datetime import date, timedelta

    original = page.viewport_size
    start = page.url
    title = 'A Remarkably Long Winter Beside the Harbor - S01E02 - Lanterns on the Water'
    queries = []
    def release(uid, name, day, **state):
        return dict(dict(uid=uid, id='local', section='tvshows', mediaType='episode', title=name,
                         startDate=day, hasFile=False, requested=False, downloading=False), **state)
    def mock(route):
        params = parse_qs(urlparse(route.request.url).query)
        queries.append(params['unmonitored'][0])
        # Two weeks into the grid is always inside the month on screen.
        middle = date.fromisoformat(params['start'][0]) + timedelta(days=14)
        day, outside = middle.isoformat(), params['start'][0]
        items = [release('1', title, day, requested=True),
                 release('2', 'Owned', day, requested=True, hasFile=True),
                 release('3', 'Fetching', day, requested=True, downloading=True),
                 release('4', 'Ignored', day),
                 release('5', 'Edge', outside, requested=True)]
        route.fulfill(json=[i for i in items if params['unmonitored'][0] == 'true' or i['requested']])
    # Resolve any CSS color through a canvas and return the lowest WCAG ratio in the grid.
    contrast = """selectors => {
        const context = document.createElement('canvas').getContext('2d', {willReadFrequently: true})
        const paint = colors => {
            context.clearRect(0, 0, 1, 1)
            for (const color of colors) { context.fillStyle = color; context.fillRect(0, 0, 1, 1) }
            return [...context.getImageData(0, 0, 1, 1).data].slice(0, 3)
        }
        const light = rgb => rgb.map(v => v / 255).map(v => v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4)
            .reduce((sum, v, i) => sum + v * [.2126, .7152, .0722][i], 0)
        return [...document.querySelectorAll(selectors)].filter(el => el.getClientRects().length).map(el => {
            const layers = []
            for (let e = el; e; e = e.parentElement) layers.unshift(getComputedStyle(e).backgroundColor)
            const [a, b] = [light(paint(layers)), light(paint([...layers, getComputedStyle(el).color]))]
            return [Math.round((Math.max(a, b) + .05) / (Math.min(a, b) + .05) * 100) / 100,
                    el.textContent.trim() || el.dataset.status || el.tagName]
        })
    }"""
    page.route('**/api/v1/calendar?*', mock)
    page.set_viewport_size({'width': 1440, 'height': 900})
    try:
        page.goto('http://127.0.0.1:43337/#/tools/calendar')
        only = page.get_by_label('Only requested')
        only.wait_for()
        # Everything is on the calendar until the user narrows it down.
        assert not only.is_checked()
        page.get_by_role('button', name='Previous month').click()
        chip = page.locator('.release-entry').filter(has_text=title)
        chip.wait_for()
        assert set(queries) == {'true'}, queries

        # Each chip has its own status icon, explained by the legend.
        legend = page.get_by_role('list', name='Status legend')
        assert legend.locator('li').all_inner_texts() == [
            'On disk', 'Downloading', 'Missing', 'Upcoming', 'Not requested']
        cell = page.locator('.release-grid button').filter(has=chip)
        assert cell.locator('.release-entry').evaluate_all('es => es.map(e => e.dataset.status)') == [
            'missing', 'owned', 'downloading']
        icon = "e => e.querySelector('svg').innerHTML"
        assert chip.evaluate(icon) == legend.locator('li').nth(2).evaluate(icon)
        assert page.locator('.release-entry').evaluate_all(
            "es => new Set(es.map(e => e.querySelector('svg').innerHTML)).size") == 3

        # A pointer reads the whole title from the chip, the keyboard from the focused day.
        assert chip.get_attribute('title') == title + ' · Missing'
        tip = cell.get_by_role('tooltip')
        assert not tip.is_visible()
        cell.click()
        assert not tip.is_visible()
        page.keyboard.press('ArrowRight')
        page.keyboard.press('ArrowLeft')
        tip.wait_for()
        assert tip.locator('.release-status').all_inner_texts() == [
            'Missing', 'On disk', 'Downloading', 'Not requested']
        assert title in tip.inner_text()
        assert cell.get_attribute('aria-describedby') == tip.get_attribute('id')
        assert tip.evaluate("""e => { const r = e.getBoundingClientRect()
            return r.left >= 0 && r.right <= innerWidth && r.width > 150
                && e.contains(document.elementFromPoint(r.left + 20, r.top + 20)) }""")
        page.keyboard.press('Escape')
        tip.wait_for(state='hidden')

        # Day numbers, chips and labels are readable in both themes, also outside the month.
        text = '.release-grid time, .release-grid small, .release-entry > span:last-child, .releases .release-status'
        for scheme in ('light', 'dark'):
            page.emulate_media(color_scheme=scheme)
            assert page.locator('[data-outside=true] time').count()
            low = [found for found in page.evaluate(contrast, text) if found[0] < 4.5]
            assert not low, (scheme, low)
            low = [found for found in page.evaluate(contrast, '.release-entry > svg') if found[0] < 3]
            assert not low, (scheme, low)
        page.emulate_media(color_scheme='light')

        # Phones have no room for chips: the day keeps its count and one icon per status.
        page.set_viewport_size({'width': 390, 'height': 844})
        count = cell.locator('.release-count')
        assert count.is_visible() and not chip.is_visible()
        assert count.inner_text().strip() == '4'
        assert count.locator('svg').evaluate_all('es => es.map(e => e.dataset.status)') == [
            'owned', 'downloading', 'missing', 'unrequested']
        assert page.evaluate('document.body.scrollWidth <= window.innerWidth')
        assert cell.evaluate('e => e.scrollWidth <= e.clientWidth')
        page.set_viewport_size({'width': 1440, 'height': 900})

        # Nothing is overdue before its release date.
        for _ in range(2):
            page.get_by_role('button', name='Next month').click()
        chip.wait_for()
        assert chip.get_attribute('data-status') == 'upcoming'

        # The choice survives a reload, for this user only.
        queries.clear()
        only.check()
        page.locator('.release-tip').filter(has_text='Ignored').wait_for(state='detached')
        page.reload()
        only.wait_for()
        assert only.is_checked() and set(queries) == {'false'}, queries
        keys = page.evaluate("Object.keys(localStorage).filter(k => k.startsWith('hamster.calendar.requested.'))")
        assert len(keys) == 1 and len(keys[0].rsplit('.', 1)[1]) == 36, keys
        page.evaluate('key => localStorage.removeItem(key)', keys[0])
    finally:
        page.unroute('**/api/v1/calendar?*', mock)
        page.emulate_media(color_scheme='null')
        page.set_viewport_size(original)
        page.goto(start)
        page.locator('.movie').first.wait_for()


def check_missing(page):
    original = page.viewport_size
    checked = lambda phase, **more: dict(checkedAt='2026-01-01T10:00:00Z', phase=phase, **more)
    def row(id, title, subtitle, section='tvshows', group='show', total=3, season=1, **more):
        return dict(section=section, id=group, itemId=id, title=title, subtitle=subtitle, art=None,
                    groupId=group, groupTitle='Skyline' if section == 'tvshows' else 'Atlas',
                    groupTotal=total, season=season, seasonTotal=2 if season == 1 else 1,
                    downloading=False, search=None) | more
    rows = [
        row('e2', 'Skyline', 'S1 E2 · Harbor', search=checked('skipped', skipped={})),
        row('e10', 'Skyline', 'S1 E10 · Return', downloading=True),
        row('e1', 'Skyline', 'S2 E1 · North', season=2),
        row('a1', 'Aurora', 'Atlas', section='albums', group='artist', total=2, season=None),
        row('a2', 'Zenith', 'Atlas', section='albums', group='artist', total=2, season=None),
    ]
    upgrade = row('m1', 'River', '2024', section='movies', group='film', total=1, season=None,
                  quality='Web 720p', cutoff='Web 1080p')
    posts = []
    run = dict(running=False, total=4, done=4, found=1, sent=0, current=None, message=None)
    state = dict(run=None)
    def mock(route):
        path = urlparse(route.request.url).path.removeprefix('/api/v1/')
        if path == 'capabilities':
            data = dict(writable=True, jobs=False, media=['movies', 'tv', 'music', 'books'])
        elif path == 'missing':
            data = dict(items=rows, total=len(rows))
        elif path == 'missing/cutoff':
            assert parse_qs(urlparse(route.request.url).query)['sections'] == ['movies,tvshows']
            data = dict(items=[upgrade], total=1)
        elif path == 'missing/search':
            posts.append((path, route.request.post_data_json))
            data = dict(found=True, title='Skyline', confirmToken='token', client=dict(name='Primary client'),
                        release=dict(title='Skyline.S02E01.1080p.WEB', score=2000, indexer='Source',
                                     quality=dict(name='Web 1080p')))
        elif path == 'missing/search-all':
            if route.request.method == 'POST':
                posts.append((path, route.request.post_data_json))
                state['run'] = run
                data = run | dict(running=True, done=0, found=0, current='e2')
            else:
                data = state['run']
        elif path == 'automation/confirm':
            posts.append((path, route.request.post_data_json))
            rows[2]['search'] = checked('queued', client='Primary client')
            data = dict(grabbed=True)
        else:
            return route.fallback()
        route.fulfill(json=data)
    page.route('**/api/v1/**', mock)
    page.goto('http://127.0.0.1:43337/#/tools/missing')
    page.reload()
    show = page.get_by_role('region', name='Skyline', exact=True)
    show.wait_for()
    # One heading per show, with its seasons, instead of a row per episode.
    assert page.locator('.wanted').get_by_text('Skyline', exact=True).count() == 1
    assert [h.replace('\n', ' ') for h in show.locator('h3').all_inner_texts()] == ['Season 1 · 2', 'Season 2 · 1']
    assert show.locator('.wanted-row a').all_inner_texts()[:2] == ['E2 · Harbor', 'E10 · Return']
    page.get_by_role('region', name='Atlas', exact=True).get_by_text('Albums · 2 missing').wait_for()
    show.get_by_text(re.compile('^Last searched .* · No releases found$')).wait_for()
    assert not page.get_by_role('button', name='Search now for Skyline S1 E10 · Return').count()
    # The list lines up with the tabs above it.
    left = lambda selector: page.locator(selector).first.bounding_box()['x']
    page.set_viewport_size({'width': 1440, 'height': 900})
    assert abs(left('.library-toolbar') - left('.wanted-groups')) < 1
    page.get_by_role('button', name='Search now for Skyline S2 E1 · North').click()
    match = page.locator('.wanted-match')
    match.get_by_text('Skyline.S02E01.1080p.WEB').wait_for()
    assert posts == [('missing/search', dict(itemId='e1'))]
    page.set_viewport_size({'width': 390, 'height': 844})
    assert page.evaluate('document.documentElement.scrollWidth <= innerWidth')
    match.get_by_role('button', name='Download').click()
    show.get_by_text(re.compile('^Last searched .* · Sent to Primary client$')).wait_for()
    assert posts.pop() == ('automation/confirm', dict(confirmToken='token'))
    # A run covers the visible titles, except those already downloading.
    page.get_by_role('button', name='Search all visible').click()
    page.get_by_text('Searched 4 of 4 · 1 to review').wait_for()
    assert posts.pop() == ('missing/search-all', dict(itemIds=['e2', 'e1', 'a1', 'a2']))
    page.get_by_role('button', name='Cutoff unmet').click()
    page.get_by_text('Movies · 2024 · Web 720p, cutoff Web 1080p').wait_for()
    assert page.url.endswith('?view=cutoff')
    page.unroute('**/api/v1/**', mock)
    page.set_viewport_size(original)

def check_activity(page):
    from urllib.parse import parse_qs, urlsplit

    original = page.viewport_size
    title = 'Harbor Lights'
    source = 'Harbor.Lights.2024.1080p.' + 'LongReleaseName' * 5 + '.mkv'
    requests = []
    bulk = []
    def mock(route):
        url = urlsplit(route.request.url)
        path = url.path.removeprefix('/api/v1/')
        params = parse_qs(url.query)
        if path == 'capabilities':
            data = dict(writable=True, jobs=False, media=['movies', 'tv'])
        elif path == 'activity/counts':
            # A retry loop of routine failures must not raise the Failed badge.
            data = dict(active=1, importing=0, failed=0, failedRoutine=13442, archived=0,
                        stuckImporting=0, unmatchedPending=2,
                        unreachable=[dict(name='Backup client', type='sabnzbd')])
        elif path == 'queue':
            data = [dict(id='job', title=source, media=dict(movieId='movie', movieTitle=title),
                         status='downloading', progress=42, eta=120, clientType='transmission',
                         downloadClient='Primary client', size='1073741824', remaining='622770258')]
        elif path == 'queue/history' and params.get('status') == ['failed']:
            requests.append(params)
            data = dict(data=[],meta=dict(lastPage=1,currentPage=1,total=0))
        elif path == 'queue/archive-failures':
            body = route.request.post_data_json
            bulk.append(body)
            data = dict(count=13442, before=1767225600000,
                        batch=None if body.get('dryRun') or body.get('restore') else 'batch-1')
        elif path == 'history/summary':
            data = dict(summary=dict(grabbed=11, import_completed=7, download_failed=2, import_failed=1))
        elif path == 'history':
            requests.append(params)
            data = dict(data=[dict(id='entry', eventType='import_completed',
                                  createdAt='2026-03-15T13:00:00Z', data=dict(filesImported=2),
                                  sourceTitle=title if params.get('q') == ['harbor lights'] else 'Nightfall')])
            if params.get('q') == ['repeated grabs']:
                # Two grabs of one title differ only by release name.
                data = dict(data=[dict(id=group, eventType='download_failed',
                                      createdAt='2026-03-15T13:00:00Z', data={},
                                      errorMessage='Unpacking failed, CRC error',
                                      media=dict(movieId='movie', movieTitle=title),
                                      sourceTitle=source.replace('.mkv', '-' + group))
                                 for group in ('ONE', 'TWO')])
        elif path == 'imports/roots':
            data = [dict(id='root', name='Films', media='movies')]
        elif path == 'files/browse-completed':
            data = dict(entries=[dict(relativePath='done/' + source, kind='movie')],
                        importing=[], truncated=False, skipped=0)
        elif path == 'downloadclients':
            data = [dict(id='client', name='Primary client')]
        elif path == 'downloadclients/client/browse':
            folder = params.get('path', [''])[0]
            data = (dict(path='/downloads/done', parentPath='/downloads',
                         items=[dict(name=source, path='/downloads/done/' + source,
                                     isDirectory=False, size=1048576)]) if folder == '/downloads/done'
                    else dict(path='/downloads', items=[
                        dict(name='done', path='/downloads/done', isDirectory=True)]))
        elif path == 'unmatched/stats':
            data = dict(pending=2, ignored=0, matched=0)
        elif path == 'unmatched':
            data = [dict(id='movie', fileName=source, relativePath='done/' + source,
                         mediaType='movies', rootFolderId='root', size='1048576'),
                    dict(id='song', fileName='Sunrise.flac', mediaType='music')]
        else:
            return route.fallback()
        route.fulfill(json=data)

    def fits():
        assert page.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1'), page.url
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), page.url

    page.route('**/api/v1/**', mock)
    try:
        page.set_viewport_size(dict(width=320, height=800))
        # A separate document keeps these fixtures out of later React Query caches.
        page.goto('http://127.0.0.1:43337/?qa=activity#/movies')
        page.locator('.download-trigger').click()
        page.locator('.download-flyout').get_by_text(title,exact=True).click()
        page.get_by_role('heading',name='Selected transfer').wait_for()
        page.get_by_role('link',name='Show all transfers').click()
        nav = page.locator('.activity-nav')
        page.get_by_text('Backup client unreachable', exact=True).wait_for()
        assert page.get_by_label('Download progress for ' + title).evaluate('el=>el.value') == 42
        page.locator('.activity-transfer').get_by_text('Source', exact=True).click()
        page.get_by_text(source, exact=True).wait_for()
        fits()
        page.goto('http://127.0.0.1:43337/?qa=activity#/tools/activity/failed?severity=routine')
        page.get_by_label('Failure type').locator('option[value=routine]').filter(has_text='13,442').wait_for(state='attached')
        tab = page.locator('.activity-switch').get_by_role('link', name='Failed')
        assert tab.inner_text().strip() == 'Failed', tab.inner_text()
        prompts = []
        page.once('dialog', lambda d: (prompts.append(d.message), d.accept()))
        page.get_by_role('button', name='Archive all routine').click()
        page.get_by_text('Archived 13,442 failures.', exact=True).wait_for()
        assert 'Archive all 13,442 routine failures?' in prompts[0], prompts
        assert bulk[:2] == [dict(restore=False, dryRun=True),
                            dict(restore=False, before=1767225600000)], bulk
        page.get_by_role('button', name='Undo', exact=True).click()
        page.get_by_text('Restored 13,442 failures.', exact=True).wait_for()
        assert bulk[2] == dict(restore=True, batch='batch-1'), bulk
        fits()
        page.get_by_label('Search failures').fill('disk full')
        page.get_by_label('Search failures').press('Enter')
        page.get_by_text('No matching failures',exact=True).wait_for()
        assert requests[-1]['severity']==['routine'] and requests[-1]['q']==['disk full'],requests
        fits()
        nav.get_by_role('link', name='History').click()
        page.locator('[data-event="failures"]').get_by_text('3', exact=True).wait_for()
        page.locator('.activity-rollup [data-event="imported"]').click()
        page.get_by_label('Search history').fill('harbor lights')
        page.get_by_label('Search history').press('Enter')
        page.get_by_text(title, exact=True).wait_for()
        page.get_by_text('2 files', exact=True).wait_for()
        assert requests[-1].get('eventType') == ['import_completed'], requests
        fits()
        page.get_by_label('Search history').fill('repeated grabs')
        page.get_by_label('Search history').press('Enter')
        for group in ('ONE', 'TWO'):
            release = source.replace('.mkv', '-' + group)
            row = page.locator('.activity-transfer').filter(has_text=release)
            row.get_by_text(release, exact=True).wait_for()
            row.get_by_text('Unpacking failed, CRC error', exact=True).wait_for()
        fits()
        nav.get_by_role('link', name='Imports').click()
        page.get_by_label('Registered folder').wait_for()
        fits()
        page.get_by_role('button', name='Downloads', exact=True).click()
        page.get_by_text(source, exact=True).wait_for()
        fits()
        page.get_by_role('button', name='Browse client', exact=True).click()
        page.get_by_label('Download client', exact=True).select_option('client')
        page.get_by_role('button', name='done', exact=True).click()
        page.get_by_role('link', name='Download ' + source).wait_for()
        fits()
        page.get_by_role('button', name='Up', exact=True).click()
        page.get_by_role('button', name='done', exact=True).wait_for()
        page.get_by_role('link', name='Review', exact=True).click()
        page.get_by_text('Sunrise.flac', exact=True).wait_for()
        fits()
        page.get_by_label('Media on this page').select_option('movies')
        assert not page.get_by_text('Sunrise.flac', exact=True).count()
        page.get_by_text(source, exact=True).wait_for()
    finally:
        page.unroute('**/api/v1/**', mock)
        page.set_viewport_size(original)

def check_release_dialog(page):
    from urllib.parse import parse_qs, urlsplit

    original=page.viewport_size
    show='00000000-0000-0000-0000-000000000001'
    prefix='tvshows/'+show
    show_data=dict(id=show,title='Harbor Lights',year=2026,episodeCount=4,downloadedEpisodeCount=2,
                   seasons=[dict(seasonNumber=n,episodes=[
                       dict(id=str(n),episodeNumber=1,title='Arrival',hasFile=True),
                       dict(id=str(n)+'b',episodeNumber=2,title='The Crossing',requested=True,hasFile=False)])
                       for n in (1,2)])
    searches=[]
    posts=[]
    options=[]
    pending=[]
    release=dict(title='Harbor.Lights.1080p',token='first',protocol='usenet',indexer='News',size=4500)
    def mock(route):
        url=urlsplit(route.request.url)
        path=url.path.removeprefix('/api/v1/')
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['tv']))
        if path=='tvshows':
            return route.fulfill(json=[show_data])
        if path==prefix:
            return route.fulfill(json=show_data)
        if path in ('qualityprofiles','downloadclients'):
            options.append(path)
            return route.fulfill(json=[dict(id='option',name='Custom',enabled=True)])
        if path.endswith('/releases'):
            searches.append((path,parse_qs(url.query)['q'][0]))
            if '/episodes/1/' in path:
                pending.append(route)
                return
            return route.fulfill(json=dict(sources=1,skippedIndexers=[],results=[
                release,dict(release,title='Harbor.Lights.480p',token='second',accepted=False)],
                clients=[dict(id='client',name='Downloader',protocol='usenet')]))
        if path.startswith(prefix+'/') and route.request.method=='POST':
            posts.append((path,route.request.post_data_json))
            return route.fulfill(json=dict(found=True,release=release,profile='HD',
                confirmToken='ok',client=dict(name='Downloader'),skippedIndexers=[]))
        return route.fallback()

    page.route('**/api/v1/**',mock)
    try:
        page.set_viewport_size(dict(width=375,height=812))
        page.goto('http://127.0.0.1:43337/?qa=releases#/tvshows')
        page.get_by_role('button',name='Find releases for Harbor Lights').click()
        dialog=page.locator('dialog.release-dialog')
        def press(name):
            dialog.get_by_role('button',name=name,exact=True).click()
        dialog.locator('.release-item').first.wait_for()
        assert searches==[(prefix+'/releases','Harbor Lights 2026')]
        assert not dialog.get_by_role('checkbox').count() and not options and not posts
        check_width(page)
        episode=dialog.get_by_label('Episode',exact=True)
        with page.expect_request('**/episodes/1/releases?*'):
            episode.select_option('1')
        episode.select_option('1b')
        dialog.locator('.release-item').first.wait_for()
        assert searches[-1]==(prefix+'/episodes/1b/releases','Harbor Lights 2026 S01E02')
        pending.pop().fulfill(json=dict(sources=1,results=[],clients=[],skippedIndexers=[]))
        press('Edit search')
        query=dialog.get_by_label('Release name')
        query.fill('Other spelling')
        query.press('Enter')
        press('Filters')
        dialog.get_by_label('Filter results').fill('480p')
        dialog.get_by_label('Sort releases').select_option('small')
        with page.expect_response('**/episodes/1b/releases?*'):
            press('Refresh releases')
        assert searches[-2:]==[(prefix+'/episodes/1b/releases','Other spelling')]*2
        assert dialog.get_by_label('Filter results').input_value()=='480p'
        assert dialog.get_by_label('Sort releases').input_value()=='small'
        assert dialog.locator('.release-item').count()==1
        press('Download Harbor.Lights.480p')
        assert not dialog.get_by_label('Download client').count() and not posts
        press('Queue anyway')
        dialog.get_by_text('Queued',exact=True).wait_for()
        assert posts==[(prefix+'/episodes/1b/download',dict(token='second',downloadClientId='client',overrideProfile=True))]
        press('Best match')
        assert not options and not dialog.get_by_label('Look for').count()
        episode.select_option('')
        dialog.get_by_label('Look for').select_option('/season/2/redownload')
        press('Profile & client')
        dialog.get_by_label('Quality profile').select_option('option')
        press('Preview new copy')
        press('Confirm download')
        dialog.get_by_text('Added to queue.',exact=False).wait_for()
        assert posts[1:]==[(prefix+'/season/2/redownload',dict(qualityProfileId='option')),
                           (prefix+'/season/2/redownload',dict(confirmToken='ok'))]
        check_width(page)
        page.keyboard.press('Escape')
        dialog.wait_for(state='detached')
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)

def check_release_autosearch(page):
    from urllib.parse import parse_qs, urlsplit

    searches=[]
    def indexers(route):
        q=parse_qs(urlsplit(route.request.url).query)['q'][0]
        searches.append(q)
        route.fulfill(json=dict(sources=1,skippedIndexers=[],results=[
            dict(title=q.replace(' ','.')+'.1080p',token='t'+str(len(searches)),protocol='usenet',indexer='News',size=4500)],clients=[]))
    page.route('**/api/v1/capabilities',lambda r:r.fulfill(json={'writable':True,'jobs':False,'media':['movies','tv']}))
    for pat in ('for-you','recommendations/*'):
        page.route('**/api/v1/'+pat,lambda r:r.fulfill(json={'cards':[],'lanes':[]}))
    page.route('**/api/v1/watch-providers/*',lambda r:r.fulfill(json={'providers':{},'links':[]}))
    page.route('**/api/v1/movies/discover?*',lambda r:r.fulfill(json=dict(page=1,totalPages=1,results=[])))
    page.route('**/api/v1/tvshows/discover?*',lambda r:r.fulfill(json=dict(page=1,totalPages=1,results=[])))
    page.route('**/api/v1/me/library/status?*',lambda r:r.fulfill(json=dict(items={},defaults={})))
    page.route('**/api/v1/discovery/search?*',lambda r:r.fulfill(json=[
        dict(title='Long Way Home',year=2024,providerId='154',overview='A trip across the ocean.')]))
    page.route('**/api/v1/for-you/extras/movie/*',lambda r:r.fulfill(json={'key':None,'cast':[]}))
    page.route('**/api/v1/indexers/search?*',indexers)
    try:
        # The standalone Direct tab never searches on its own.
        page.goto('http://127.0.0.1:43337/#/tools/discover/direct')
        page.get_by_label('Release name').wait_for()
        page.wait_for_timeout(300)
        assert not searches,searches
        page.goto('http://127.0.0.1:43337/#/tools/discover/movies')
        page.get_by_label('Search catalog').fill('Long way')
        page.get_by_label('Search catalog').press('Enter')
        page.locator('.discover-result').click()
        with page.expect_request('**/api/v1/indexers/search?*'):
            page.get_by_role('button',name='Download options').click()
        dialog=page.locator('dialog.release-dialog')
        dialog.locator('.release-item').wait_for()
        assert searches==['Long Way Home 2024'],searches
        assert dialog.get_by_label('Release name').input_value()=='Long Way Home 2024'
        # The form stays open so the user can refine and search again.
        dialog.get_by_label('Release name').fill('Long Way Home 4K')
        dialog.get_by_label('Release name').press('Enter')
        dialog.get_by_text('Long.Way.Home.4K.1080p',exact=False).wait_for()
        assert searches==['Long Way Home 2024','Long Way Home 4K'],searches
        check_width(page)
    finally:
        for pat in ('capabilities','for-you','recommendations/*','watch-providers/*','movies/discover?*',
                    'for-you/extras/movie/*','tvshows/discover?*','me/library/status?*','discovery/search?*','indexers/search?*'):
            page.unroute('**/api/v1/'+pat)

def check_episode_actions(page):
    from urllib.parse import parse_qs, urlsplit

    original=page.viewport_size
    show='00000000-0000-0000-0000-000000000002'
    prefix='tvshows/'+show
    episodes=[dict(id='second',episodeNumber=1,title='Return',requested=False,hasFile=False)]
    data=dict(id=show,title='Harbor Lights',year=2026,episodeCount=2,downloadedEpisodeCount=1,
              seasons=[dict(seasonNumber=1,episodes=[
                  dict(id='first',episodeNumber=1,title='Arrival',hasFile=True)]),
                       dict(seasonNumber=2,episodes=episodes)])
    searches=[]
    writes=[]
    def mock(route):
        url=urlsplit(route.request.url)
        path=url.path.removeprefix('/api/v1/')
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['tv']))
        if path=='tvshows':
            return route.fulfill(json=[data])
        if path==prefix:
            return route.fulfill(json=data)
        if path.startswith(('tags','me/library')):
            return route.fulfill(json=[])
        if path.endswith('/releases'):
            searches.append((path,parse_qs(url.query)['q'][0]))
            return route.fulfill(json=dict(sources=1,results=[],clients=[],skippedIndexers=[]))
        if path.startswith(prefix+'/') and route.request.method!='GET':
            body=route.request.post_data_json
            writes.append((route.request.method,path,body))
            if path.endswith('/second/request'):
                episodes[0]['requested']=body['requested']
            if path.endswith('/season/2/episodes'):
                episodes.append(dict(id='added',episodeNumber=2,title=body['titles'][0],hasFile=False))
            if path.endswith('/episodes/added'):
                episodes.pop()
            return route.fulfill(json={})
        return route.fallback()

    page.route('**/api/v1/**',mock)
    try:
        page.set_viewport_size(dict(width=320,height=780))
        page.goto('http://127.0.0.1:43337/?qa=episodes#/tvshows/'+show)
        guide=page.locator('.episode-list')
        def button(name):
            return guide.get_by_role('button',name=name,exact=True)
        page.get_by_role('button',name='More actions',exact=True).click()
        menu=page.locator('.item-tools')
        menu.get_by_text('Metadata',exact=True).wait_for()
        assert 'Manage episodes' not in menu.inner_text() and 'Rename' not in menu.inner_text()
        page.keyboard.press('Escape')
        button('Manage episodes').click()
        assert not button('Remove S01E01').count()
        button('Season 2').click()
        button('Add episodes').click()
        form=guide.locator('.add-episodes')
        assert form.locator('[name=season]').input_value()=='2'
        assert form.locator('[name=first]').input_value()=='2'
        check_width(page)
        form.locator('textarea').fill('Departure')
        button('Add episodes').click()
        button('Remove S02E02').wait_for()
        assert writes==[('POST',prefix+'/season/2/episodes',dict(firstEpisode=2,titles=['Departure'],requested=False))]
        page.once('dialog',lambda dialog:dialog.accept())
        button('Remove S02E02').click()
        button('Remove S02E02').wait_for(state='detached')
        assert writes[-1]==('DELETE',prefix+'/episodes/added',dict(confirm=True))
        button('Request S02E01').click()
        button('Unrequest S02E01').wait_for()
        assert not button('Remove S02E01').count()
        button('Done managing episodes').click()
        button('Find releases for S02E01').click()
        dialog=page.locator('dialog.release-dialog')
        dialog.get_by_role('button',name='Refresh releases').wait_for()
        assert dialog.get_by_label('Episode',exact=True).input_value()=='second'
        assert searches==[(prefix+'/episodes/second/releases','Harbor Lights 2026 S02E01')]
        check_width(page)
        page.keyboard.press('Escape')
        dialog.wait_for(state='detached')
        assert button('Season 2').get_attribute('aria-pressed')=='true'
        button('Unrequest S02E01').click()
        button('Request S02E01').wait_for()
        assert writes[2:]==[('POST',prefix+'/episodes/second/request',dict(requested=b)) for b in (True,False)]
        check_width(page)
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)

def check_season_requests(page):
    from urllib.parse import urlsplit

    original=page.viewport_size
    show='00000000-0000-0000-0000-000000000003'
    prefix='tvshows/'+show
    seasons=[dict(seasonNumber=n,episodes=[dict(
        id=str(n),episodeNumber=1,title='Arrival',hasFile=n==1,
        downloading=n==3,requested=n==4,airDate='2999-01-01' if n==6 else None
    )]) for n in (0,1,2,3,4,5,6)]
    data=dict(id=show,title='Harbor Lights',seasons=seasons)
    writes=[]
    def mock(route):
        path=urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['tv']))
        if path=='tvshows':
            return route.fulfill(json=[data])
        if path==prefix:
            return route.fulfill(json=data)
        if path.startswith(prefix+'/season/') and route.request.method=='POST':
            n=int(path.split('/')[-2])
            writes.append((path,route.request.post_data_json))
            if n==5 and len(writes)==2:
                return route.fulfill(status=409,json=dict(error='Try again.'))
            seasons[n]['episodes'][0]['requested']=True
            return route.fulfill(json=dict(seasonNumber=n,requested=True))
        return route.fallback()

    page.route('**/api/v1/**',mock)
    try:
        page.set_viewport_size(dict(width=375,height=760))
        page.goto('http://127.0.0.1:43337/?qa=seasons#/tvshows/'+show)
        guide=page.locator('.episode-list')
        def button(name):
            return guide.get_by_role('button',name=name,exact=True)
        button('Season 1').press('ArrowRight')
        assert button('Season 2').get_attribute('aria-pressed')=='true'
        button('Request seasons').click()
        picker=page.locator('dialog.season-picker')
        def checkbox(name):
            return picker.get_by_role('checkbox',name=name,exact=True)
        for n in (1,3,4):
            assert checkbox('Season '+str(n)).is_disabled()
        picker.get_by_text('All regular seasons').click()
        assert not checkbox('Specials').is_checked()
        picker.get_by_text('3 new episodes · 1 upcoming').wait_for()
        check_width(page)
        picker.get_by_text('Clear',exact=True).click()
        assert not picker.locator('input:checked').count()
        page.keyboard.press('Escape')
        picker.wait_for(state='detached')
        assert not writes

        page.set_viewport_size(dict(width=1440,height=900))
        button('Request seasons').click()
        checkbox('Season 2').check()
        checkbox('Season 5').check()
        picker.get_by_text('Request 2 seasons').click()
        picker.get_by_text('Season 5: Try again.',exact=False).wait_for()
        assert checkbox('Season 2').is_disabled() and checkbox('Season 5').is_checked()
        picker.get_by_text('Request 1 season',exact=True).click()
        picker.wait_for(state='detached')
        guide.get_by_role('combobox',name='Season').select_option('0')
        button('Request season').click()
        guide.get_by_text('Specials requested.',exact=True).wait_for()
        assert writes==[(prefix+'/season/'+str(n)+'/request',dict(requested=True)) for n in (2,5,5,0)]
        assert not button('Request season').count()
        check_width(page)
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)

def check_watched(page):
    from urllib.parse import urlsplit

    original=page.viewport_size
    base='http://127.0.0.1:43337/'
    show='00000000-0000-0000-0000-000000000004'
    films=[dict(id=f'00000000-0000-0000-0000-0000000001{n:02}',title=title,year=2024,runtime=100,hasFile=owned)
           for n,(title,owned) in enumerate((('Amber',True),('Basalt',True),('Cobalt',True),('Dune Grass',False)))]
    episodes=[dict(id=f'e{n}',episodeNumber=n,title=f'Part {n}',hasFile=n<4,episodeFileId=f'f{n}' if n<4 else None,
                   airDate='2999-01-01' if n==5 else '2020-01-01') for n in range(1,6)]
    series=dict(id=show,title='Harbor Lights',episodeCount=5,downloadedEpisodeCount=3,
                seasons=[dict(seasonNumber=1,episodes=episodes)])
    other=dict(id=show[:-1]+'5',title='Skyfall Bay',episodeCount=2,downloadedEpisodeCount=2)
    seen=dict(movie={films[0]['id']},episode=set())
    resume=[dict(id='file',kind='movie',itemId=films[1]['id'],title='Basalt',section='movies',
                 at='2026-01-01T00:00:00Z',start=1500,duration=6000,transcode=False)]
    writes=[]
    def mock(route):
        path=urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['movies','tv']))
        if path=='user/watched' and route.request.method=='PUT':
            body=route.request.post_data_json
            body.pop('userId')
            writes.append(body)
            change=seen[body['kind']].update if body['watched'] else seen[body['kind']].difference_update
            change(body['ids'])
            return route.fulfill(status=204)
        if path=='user/watched':
            count=len(seen['episode']&{'e1','e2','e3'})
            return route.fulfill(json=dict(movies=[dict(id=i,watchedAt='2026-01-01T00:00:00Z') for i in seen['movie']],
                shows=[dict(id=show,watched=count,available=3)] if count else []))
        if path=='user/watched/'+show:
            return route.fulfill(json=[dict(id=i,watchedAt='2026-01-01T00:00:00Z') for i in seen['episode']])
        if path=='user/resume':
            return route.fulfill(json=resume)
        data={'movies':films,'tvshows':[series,other],'tvshows/'+show:series,
              'movies/'+films[1]['id']:films[1]}.get(path)
        if data is not None:
            return route.fulfill(json=data)
        if path.startswith(('tags','me/library')):
            return route.fulfill(json=[])
        return route.fallback()

    page.route('**/api/v1/**',mock)
    try:
        for size in (dict(width=390,height=844),dict(width=1440,height=900)):
            page.set_viewport_size(size)
            seen.update(movie={films[0]['id']},episode=set())
            writes.clear()
            page.goto(base+'?qa=watched-'+str(size['width'])+'#/movies')
            def tile(title):
                return page.locator('.library-entry').filter(has_text=title)
            chips=page.get_by_role('group',name='Filter library')
            tile('Amber').locator('.watched-mark').wait_for()
            assert not tile('Basalt').locator('.watched-mark').count()
            assert tile('Basalt').get_by_label('25% played').evaluate('p=>p.value')==0.25
            chips.get_by_role('button',name='Unwatched').click()
            # Watched films and films without a file are both out.
            assert page.locator('.movie strong').all_inner_texts()==['Basalt','Cobalt']
            tile('Basalt').locator('.movie').click()
            page.get_by_role('button',name='Mark Basalt watched',exact=True).click()
            page.get_by_role('button',name='Mark Basalt unwatched',exact=True).wait_for()
            assert writes==[dict(kind='movie',ids=[films[1]['id']],watched=True)],writes
            check_width(page)
            page.keyboard.press('Escape')
            page.locator('dialog[open]').wait_for(state='detached')
            assert page.locator('.movie strong').all_inner_texts()==['Cobalt']
            # The library remembers the chip, so put it back.
            chips.get_by_role('button',name='All').click()
            assert page.evaluate('document.body.scrollWidth <= window.innerWidth')

            page.goto(base+'#/tvshows/'+show)
            guide=page.locator('.episode-list')
            def button(name):
                return guide.get_by_role('button',name=name,exact=True)
            # Nobody has started this show, so the air date stays in front.
            guide.locator('.episode-upcoming').filter(has_text='S01E05').wait_for()
            button('Mark S01E01 watched').click()
            guide.locator('.episode-upcoming').filter(has_text='Next up').get_by_text('S01E02 · Part 2').wait_for()
            check_width(page)
            button('Mark Season 1 watched').click()
            button('Mark Season 1 unwatched').wait_for()
            # Episode 5 has not aired. Episode 4 has no file but was broadcast.
            assert writes[-1]==dict(kind='episode',ids=['e1','e2','e3','e4'],watched=True),writes
            guide.get_by_text('4 watched',exact=False).first.wait_for()
            guide.locator('.episode-upcoming').filter(has_text='S01E05').wait_for()
            button('Mark S01E02 unwatched').click()
            button('Mark S01E02 watched').wait_for()
            # Next up never goes back to a gap before the episode seen last.
            guide.locator('.episode-upcoming').filter(has_text='S01E05').wait_for()
            check_width(page)
            page.keyboard.press('Escape')
            tile('Harbor Lights').get_by_label('2 of 3 episodes watched').wait_for()
            chips.get_by_role('button',name='Unwatched').click()
            assert page.locator('.movie strong').all_inner_texts()==['Harbor Lights','Skyfall Bay']
            chips.get_by_role('button',name='All').click()
            seen['episode'].add('e2')
            page.goto(base+'?qa=done-'+str(size['width'])+'#/tvshows')
            tile('Harbor Lights').locator('.watched-mark').wait_for()
            chips.get_by_role('button',name='Unwatched').click()
            assert page.locator('.movie strong').all_inner_texts()==['Skyfall Bay']
            chips.get_by_role('button',name='All').click()
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)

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
            page.goto('http://127.0.0.1:43337/#/tools/watchlist/pending')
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

def check_tv_removal(page):
    # Intercept all writes. The server used by browser smoke is read-only.
    original=page.viewport_size
    reviews=[]
    confirmed=[]
    def series(route):
        show=route.fetch().json()
        show['seasons'][0]['episodes'][0]['requested']=True
        route.fulfill(json=show)
    def preview(route):
        choice=route.request.post_data_json
        reviews.append(choice)
        route.fulfill(json=dict(token=str(len(reviews)),title='Skyline',
            seasonNumber=choice.get('seasonNumber'),deleteFiles=choice['deleteFiles'],
            episodeCount=1,files=[dict(id='file',path='Skyline/S01E01.mkv',bytes=5000)]))
    def confirm(route):
        confirmed.append(route.request.post_data_json)
        route.fulfill(json={'deleted':0})
    handlers={
        'capabilities':lambda r:r.fulfill(json=dict(writable=True,jobs=False,media=['tv'])),
        'tvshows/*':series,
        'tvshows/*/removal/preview':preview,
        'tvshows/*/removal/confirm':confirm,
    }
    for path,handler in handlers.items():
        page.route('**/api/v1/'+path, handler)
    try:
        page.set_viewport_size(dict(width=320,height=780))
        page.goto('http://127.0.0.1:43337/?qa=tv#/tvshows')
        page.locator('.movie').first.click()
        page.locator('.episode-list').get_by_role('button',name='Unrequest season').click()
        dialog=page.locator('dialog.tv-removal')
        disk=dialog.get_by_role('checkbox')
        disk.wait_for()
        assert not disk.is_checked() and reviews==[dict(seasonNumber=1,deleteFiles=False)]
        disk.check()
        dialog.get_by_role('button',name='Delete permanently').wait_for()
        page.wait_for_function("document.querySelector('.tv-removal .destroy:enabled')")
        assert reviews[-1]==dict(seasonNumber=1,deleteFiles=True)
        check_width(page)
        page.keyboard.press('Escape')
        dialog.wait_for(state='detached')
        assert not confirmed
        page.get_by_role('button',name='More actions',exact=True).click()
        page.locator('.item-tools').get_by_role('button',name='Remove from library').click()
        disk.wait_for()
        assert not disk.is_checked() and reviews[-1]==dict(deleteFiles=False)
        dialog.get_by_role('button',name='Remove from library').click()
        page.wait_for_function("location.hash === '#/tvshows'")
        assert confirmed==[dict(token=str(len(reviews)),confirm='keep')]
    finally:
        for path,handler in handlers.items():
            page.unroute('**/api/v1/'+path,handler)
        page.set_viewport_size(original)

def check_track_playback(page):
    # A local audio fixture keeps the transport running during navigation checks.
    audio = io.BytesIO()
    with wave.open(audio, 'wb') as output:
        output.setparams((1, 2, 8000, 0, 'NONE', 'uncompressed'))
        output.writeframes(bytes(160000))
    page.route('**/api/v1/tracks/files?*', lambda r:r.fulfill(json=[
        dict(title='Open Sea', artist='Daybreak', album='Coastline', albumId='album',id='fixture')]))
    page.route('**/api/v1/playback/stream/fixture*',lambda r:r.fulfill(
        content_type='audio/wav',body=audio.getvalue()))
    page.goto('http://127.0.0.1:43337/#/tools/tracks')
    page.locator('.library-collection .toolbar h1').get_by_text('Tracks',exact=True).wait_for()
    assert page.locator('.heading.subtabs > *').all_text_contents() == ['Albums','Artists','Tracks']
    assert not page.get_by_text('MusicBrainz',exact=True).count()
    assert page.locator('.library-collection').evaluate('el=>el.scrollWidth <= el.clientWidth+1')
    page.locator('.heading').get_by_role('link', name='Albums').click()
    page.locator('h1').get_by_text('Albums',exact=True).wait_for()
    page.locator('.heading').get_by_role('link', name='Artists').click()
    page.locator('h1').get_by_text('Artists',exact=True).wait_for()
    page.locator('.heading').get_by_role('link', name='Tracks').click()
    sort = page.get_by_label('Sort tracks')
    if page.evaluate("CSS.supports('appearance','base-select')"):
        sort.click()
        assert sort.evaluate("""el => el.matches(':open') &&
            getComputedStyle(el).appearance === 'base-select' &&
            el.options[0].getBoundingClientRect().width > 0""")
        page.keyboard.press('Escape')
    page.get_by_label('Search tracks').fill('Open Sea')
    page.get_by_role('button',name='Play Open Sea',exact=True).click()
    page.get_by_role('button',name='Pause',exact=True).wait_for()
    assert page.url.endswith('#/tools/tracks'),page.url
    assert page.get_by_label('Search tracks').input_value() == 'Open Sea'
    page.get_by_role('button',name='Close player').click()
    page.unroute('**/api/v1/tracks/files?*')
    page.unroute('**/api/v1/playback/stream/fixture*')

def check_auto_transcode(page):
    # The seeded movie is HEVC with AC-3 audio in Matroska. Chromium decodes
    # neither stream, so playback must transcode without asking.
    requests = []
    def record(request):
        if '/api/v1/playback/' in request.url: requests.append(request.url)
    page.on('request', record)
    note = page.get_by_text('Transcoding for this browser', exact=True)
    pause = page.get_by_role('button', name='Pause', exact=True)
    def direct():
        return [u for u in requests if re.search(r'/playback/movie/[0-9a-f-]{36}$', u)]
    def transcoded():
        return [u for u in requests if 'transcode=1' in u or u.endswith('/playback/hls')]
    def open_movie():
        requests.clear()
        page.goto('http://127.0.0.1:43337/#/movies')
        page.locator('.movie').first.click()
        page.locator('dialog h3').get_by_text('Silver River', exact=True).wait_for()
    def close():
        page.get_by_role('button', name='Close player').click()
        page.locator('.player').wait_for(state='detached')

    open_movie()
    page.get_by_role('button', name=re.compile('^Play( from beginning)? Silver River$')).click()
    note.wait_for()
    pause.wait_for()
    assert not direct(), requests
    assert transcoded(), requests
    assert not page.locator('.player [role=alert]').count()
    # The manual switch stays available.
    page.get_by_role('button', name='Play direct', exact=True).wait_for()
    close()

    # Without codec details direct play is tried, fails, and transcodes once at
    # the saved position.
    src = urlparse(next(u for u in requests if u.endswith('/info'))).path.removesuffix('/info')
    page.route('**/api/v1/playback/movie/*/info', lambda r: r.fulfill(
        json={'duration': 6, 'container': 'video/x-matroska', 'codecs': None}))
    page.evaluate('''async src => {
        const me = await (await fetch('/api/v1/me')).json()
        localStorage.setItem('hamster.playback.v1.' + me.id, JSON.stringify({updated: Date.now(),
            recent: [{src, start: 2, transcode: false, updated: Date.now() + 60000}]}))
    }''', src)
    page.reload()
    open_movie()
    page.get_by_role('button', name=re.compile('^Resume Silver River at')).click()
    note.wait_for()
    pause.wait_for()
    assert direct(), requests
    assert len(transcoded()) == 1, requests
    progressive = [u for u in transcoded() if 'transcode=1' in u]
    if progressive:
        assert parse_qs(urlparse(progressive[0]).query)['start'] == ['2'], progressive
    assert float(page.get_by_label('Playback position').input_value()) >= 1.9
    assert not page.locator('.player [role=alert]').count()
    close()
    page.unroute('**/api/v1/playback/movie/*/info')

    # A file this browser decodes plays directly, with no note.
    playable = subprocess.run(['ffmpeg', '-loglevel', 'error', '-f', 'lavfi', '-i', 'testsrc2=s=160x90:r=10',
        '-f', 'lavfi', '-i', 'sine', '-t', '6', '-c:v', 'libvpx-vp9', '-c:a', 'libopus', '-f', 'matroska', '-'],
        capture_output=True, check=True, timeout=60).stdout
    def serve(route):
        if urlparse(route.request.url).query: return route.abort()
        # Chromium only seeks when the server answers ranges.
        first = int(re.match(r'bytes=(\d+)', route.request.headers.get('range', 'bytes=0-'))[1])
        route.fulfill(status=206, content_type='video/x-matroska', body=playable[first:], headers={
            'Accept-Ranges': 'bytes', 'Content-Range': f'bytes {first}-{len(playable) - 1}/{len(playable)}'})
    page.route(re.compile(r'.*/api/v1/playback/movie/[0-9a-f-]{36}(\?.*)?$'), serve)
    page.route('**/api/v1/playback/movie/*/info', lambda r: r.fulfill(json={
        'duration': 6, 'container': 'video/x-matroska', 'codecs': ['vp09.00.40.08', 'opus']}))
    marks = []
    def record_mark(route):
        if route.request.method != 'PUT': return route.fulfill(json=[])
        marks.append(route.request.post_data_json)
        route.fulfill(status=204)
    page.route('**/api/v1/user/resume', record_mark)
    page.route('**/api/v1/capabilities', lambda r: r.fulfill(json={
        'writable': True, 'jobs': False, 'media': ['movies', 'tv', 'music', 'books']}))
    page.reload()
    open_movie()
    page.get_by_role('button', name=re.compile('^Play( from beginning)? Silver River$')).click()
    pause.wait_for()
    assert page.locator('video').evaluate('v => v.videoWidth') == 160
    assert not transcoded(), requests
    assert not note.count()
    page.get_by_role('button', name='Transcode', exact=True).wait_for()
    # Reports carry the measured length, so the server can mark a finished film.
    for _ in range(60):
        if marks and marks[-1]['start'] >= marks[-1].get('duration', 99) * 0.9: break
        page.wait_for_timeout(250)
    assert marks[-1]['kind'] == 'movie' and 5.9 < marks[-1]['duration'] < 6.2, marks
    assert marks[-1]['start'] >= marks[-1]['duration'] * 0.9, marks
    close()
    # Closing the player during the credits must not bring the position back.
    open_movie()
    page.get_by_role('button', name='Play Silver River', exact=True).wait_for()
    assert not page.get_by_role('button', name=re.compile('^Resume Silver River')).count()
    # A mark made by hand while the player is paused outlives closing it.
    seen = []
    def record_watched(route):
        if route.request.method != 'PUT':
            return route.fulfill(json={'movies': [{'id': i, 'watchedAt': '2026-01-01T00:00:00Z'} for i in seen], 'shows': []})
        body = route.request.post_data_json
        seen[:] = body['ids'] if body['watched'] else []
        route.fulfill(status=204)
    page.route('**/api/v1/user/watched', record_watched)
    page.reload()
    video = page.locator('video')
    for action, opposite in (('watched', 'unwatched'), ('unwatched', 'watched')):
        open_movie()
        page.get_by_role('button', name='Play Silver River', exact=True).click()
        page.wait_for_function("document.querySelector('video')?.currentTime > 1.2")
        pause.click()
        page.wait_for_function("document.querySelector('video').paused")
        page.wait_for_timeout(300)
        assert marks[-1]['start'] > 1, marks
        page.get_by_role('button', name='Minimize video').click()
        open_movie()
        page.get_by_role('button', name=f'Mark Silver River {action}', exact=True).click()
        page.get_by_role('button', name=f'Mark Silver River {opposite}', exact=True).wait_for()
        page.keyboard.press('Escape')
        page.locator('dialog[open]').wait_for(state='detached')
        # Moving a paused player is not playing it.
        before = len(marks)
        video.evaluate('v => { v.currentTime = 2 }')
        page.wait_for_timeout(300)
        assert video.evaluate('v => v.paused && v.currentTime') == 2
        if action == 'unwatched':
            # Playing on is, so the position counts again.
            video.evaluate('v => v.play()')
            page.wait_for_function("document.querySelector('video').currentTime > 2.3")
        close()
        page.wait_for_timeout(300)
        if action == 'watched':
            assert len(marks) == before, marks[before:]
            assert not page.evaluate('''Object.keys(localStorage).filter(k => k.startsWith('hamster.playback'))
                .some(k => JSON.parse(localStorage[k]).recent.length)''')
        else:
            assert len(marks) > before and marks[-1]['start'] > 2, marks
    page.unroute('**/api/v1/user/watched', record_watched)
    page.unroute('**/api/v1/capabilities')
    page.unroute('**/api/v1/user/resume', record_mark)
    page.unroute(re.compile(r'.*/api/v1/playback/movie/[0-9a-f-]{36}(\?.*)?$'))
    page.unroute('**/api/v1/playback/movie/*/info')
    page.evaluate("Object.keys(localStorage).filter(k => k.startsWith('hamster.playback')).forEach(k => localStorage.removeItem(k))")
    page.remove_listener('request', record)

def check_music_library(page):
    # Music opens on what the user can play, files titles under their first word
    # and plays whole albums and artists.
    audio = io.BytesIO()
    with wave.open(audio, 'wb') as output:
        output.setparams((1, 2, 8000, 0, 'NONE', 'uncompressed'))
        output.writeframes(bytes(160000))
    ids = {name: '00000000-0000-4000-8000-0000000000' + n for name, n in
           (('wall', 'a1'), ('baby', 'a2'), ('abbey', 'a3'), ('heroes', 'a4'), ('artist', 'b1'))}
    artist = dict(artistId=ids['artist'], artistName='Daybreak')
    albums = [dict(artist, id=ids['wall'], title='The Wall', trackCount=1, fileCount=1),
              dict(artist, id=ids['baby'], title='...Baby One More Time', trackCount=1, fileCount=1),
              dict(artist, id=ids['abbey'], title='Abbey Road', trackCount=1, fileCount=1),
              dict(artist, id=ids['heroes'], title='"Heroes"', trackCount=2, fileCount=0)]
    def album(route):
        row = next(a for a in albums if route.request.url.endswith('/'+a['id']))
        owned = row['fileCount'] > 0
        route.fulfill(json=dict(row,
            tracks=[dict(id='t-'+row['id'], title='Song '+row['id'], trackNumber=1, discNumber=1,
                         hasFile=owned, trackFileId='f-'+row['id'] if owned else None)],
            trackFiles=[dict(id='f-'+row['id'], path='01.flac', size=1)] if owned else []))
    streams = []
    def stream(route):
        streams.append(route.request.url.rsplit('/', 1)[1])
        route.fulfill(content_type='audio/wav', body=audio.getvalue())
    handlers = {
        'albums': lambda r: r.fulfill(json=albums),
        'albums/*': album,
        'artists/'+ids['artist']: lambda r: r.fulfill(json=dict(id=ids['artist'], name='Daybreak', monitored=True,
                                                        albums=albums)),
        'playback/stream/*': stream,
        'playback/artwork/*': lambda r: r.fulfill(content_type='image/png', body=base64.b64decode(
            'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=')),
    }
    for path, handler in handlers.items():
        page.route('**/api/v1/'+path, handler)
    try:
        # Forget the tab an earlier visit chose, after its view has unmounted.
        page.goto('http://127.0.0.1:43337/#/albums')
        page.evaluate("localStorage.removeItem('library.view.albums')")
        page.reload()
        tabs = page.get_by_role('group', name='Filter library')
        tabs.locator('[aria-pressed=true]').filter(has_text='Available').wait_for()
        titles = page.locator('.library-collection .movie strong')
        assert titles.all_text_contents() == ['Abbey Road', '...Baby One More Time', 'The Wall'], \
            titles.all_text_contents()
        tabs.get_by_role('button', name='All').click()
        titles.get_by_text('"Heroes"', exact=True).wait_for()
        assert titles.all_text_contents() == [
            'Abbey Road', '...Baby One More Time', '"Heroes"', 'The Wall'], titles.all_text_contents()
        # The chosen tab survives a reload.
        page.reload()
        tabs.locator('[aria-pressed=true]').filter(has_text='All').wait_for()
        tabs.get_by_role('button', name='Available').click()
        titles.get_by_text('The Wall', exact=True).click()
        dialog = page.locator('dialog[open]')
        dialog.get_by_role('button', name='Play all The Wall').click()
        page.get_by_role('button', name='Pause', exact=True).wait_for()
        assert streams == ['f-'+ids['wall']], streams
        page.get_by_role('button', name='Close player').click()
        page.goto('http://127.0.0.1:43337/#/artists/'+ids['artist'])
        page.locator('dialog[open]').get_by_role('button', name='Play all Daybreak').click()
        page.get_by_role('button', name='Pause', exact=True).wait_for()
        assert streams[-1] == 'f-'+ids['wall'], streams
        assert page.get_by_label('Play queue').locator('option').count() == 3
        page.get_by_role('button', name='Close player').click()
    finally:
        for path, handler in handlers.items():
            page.unroute('**/api/v1/'+path, handler)
        page.evaluate("localStorage.removeItem('library.view.albums')")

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

def check_library_status(page):
    page.route('**/api/v1/capabilities',lambda r:r.fulfill(json={
        'writable':True,'jobs':False,'media':['movies','tv']}))
    for pat in ('for-you','recommendations/*'):
        page.route('**/api/v1/'+pat,lambda r:r.fulfill(json={'cards':[],'lanes':[]}))
    page.route('**/api/v1/watch-providers/batch',lambda r:r.fulfill(json={'providers':{}}))
    page.route('**/api/v1/movies/discover?*',lambda r:r.fulfill(json=dict(page=1,totalPages=1,results=[
        dict(tmdbId=155,title='On the shelf',year=2021)])))
    page.route('**/api/v1/tvshows/discover?*',lambda r:r.fulfill(json=dict(page=1,totalPages=1,results=[])))
    page.route('**/api/v1/discovery/search?*',lambda r:r.fulfill(json=[
        dict(title='Long Way Home',year=2024,providerId='154',image='https://image.tmdb.org/t/p/w500/a.jpg'),
        dict(title='On the shelf',year=2021,providerId='155'),
        dict(title='Fetching',year=2022,providerId='156'),
        dict(title='Half there',year=2023,providerId='157')]))
    added=set()
    lookups=[]
    def status(route):
        from urllib.parse import parse_qs, urlsplit
        query=parse_qs(urlsplit(route.request.url).query)
        body=dict(section=query['section'][0],ids=query['ids'][0].split(','))
        lookups.append(body['ids'])
        known={'155':dict(status='available',libraryId='lib155',downloadId=None,files=1,total=1),
               '156':dict(status='downloading',libraryId='lib156',downloadId='d1',files=0,total=1),
               '157':dict(status='partial',libraryId='lib157',downloadId=None,files=2,total=5)}
        if '154' in added:
            known['154']=dict(status='requested',libraryId='new154',downloadId=None,files=0,total=1)
        route.fulfill(json=dict(items={k:v for k,v in known.items() if k in body['ids']},
                                defaults=dict(rootFolderId='films',qualityProfileId='hd')))
    page.route('**/api/v1/me/library/status?*',status)
    additions=[]
    def add(route):
        additions.append(route.request.post_data_json)
        added.add('154')
        route.fulfill(status=201,json=dict(id='new154'))
    page.route('**/api/v1/discovery',add)
    page.goto('http://127.0.0.1:43337/#/tools/discover/movies')
    badge=page.get_by_role('link',name='In library · Open On the shelf',exact=True).first
    badge.wait_for()
    assert badge.get_attribute('href')=='#/movies/lib155'
    page.get_by_label('Search catalog').fill('Long way')
    page.get_by_label('Search catalog').press('Enter')
    rows=page.locator('.discover-result')
    rows.nth(3).wait_for()
    # One batched lookup covers the whole result page.
    page.wait_for_function("document.querySelectorAll('.discover-result .library-status').length===3")
    assert sorted(lookups[-1])==['154','155','156','157'],lookups
    assert rows.nth(1).locator('.library-status').inner_text()=='In library'
    assert rows.nth(2).locator('.library-status').inner_text()=='Downloading'
    assert rows.nth(3).locator('.library-status').inner_text()=='Partially available · 2/5'
    assert not rows.nth(0).locator('.library-status').count()
    assert page.get_by_role('link',name='Open On the shelf',exact=True).get_attribute('href')=='#/movies/lib155'
    assert page.get_by_role('link',name='View progress for Fetching',exact=True).get_attribute('href')=='#/tools/activity?download=d1'
    assert page.get_by_role('link',name='Open Half there',exact=True).get_attribute('href')=='#/movies/lib157'
    page.get_by_role('button',name='Add Long Way Home',exact=True).click()
    page.get_by_role('link',name='Open Long Way Home',exact=True).wait_for()
    assert rows.nth(0).locator('.library-status').inner_text()=='Requested'
    assert not page.locator('dialog[open]').count()
    assert len(additions)==1,additions
    a=additions[0]
    assert (a['kind'],a['providerId'],a['title'],a['year'])==('movies','154','Long Way Home',2024),a
    assert (a['rootFolderId'],a['qualityProfileId'])==('films','hd'),a
    page.get_by_role('status').filter(has_text='Long Way Home added.').wait_for()
    assert page.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1')
    for pat in ('capabilities','for-you','recommendations/*','watch-providers/batch','movies/discover?*',
                'tvshows/discover?*','discovery/search?*','me/library/status?*','discovery'):
        page.unroute('**/api/v1/'+pat)

def check_member_request(page):
    from urllib.parse import parse_qs, urlsplit
    def member(route):
        data=route.fetch().json()
        route.fulfill(json={**data,'isAdmin':False})
    page.route('**/api/v1/me',member)
    page.route('**/api/v1/capabilities',lambda r:r.fulfill(json={'writable':True,'jobs':False,'media':['movies','tv']}))
    for pat in ('for-you','recommendations/*'):
        page.route('**/api/v1/'+pat,lambda r:r.fulfill(json={'cards':[],'lanes':[]}))
    page.route('**/api/v1/watch-providers/batch',lambda r:r.fulfill(json={'providers':{}}))
    lane=lambda kind:dict(page=1,totalPages=1,results=[dict(tmdbId=301,title=kind+' wish',year=2024),
                                                       dict(tmdbId=302,title=kind+' owned',year=2023)])
    page.route('**/api/v1/movies/discover?*',lambda r:r.fulfill(json=lane('Movie')))
    page.route('**/api/v1/tvshows/discover?*',lambda r:r.fulfill(json=lane('Show')))
    asked=set()
    def status(route):
        ids=parse_qs(urlsplit(route.request.url).query)['ids'][0].split(',')
        items={'302':dict(status='available',libraryId='lib302',downloadId=None,files=1,total=1)}
        if '301' in asked:
            items['301']=dict(status='requested',libraryId=None,downloadId=None,files=0,total=0)
        route.fulfill(json=dict(items={k:v for k,v in items.items() if k in ids},defaults=None))
    page.route('**/api/v1/me/library/status?*',status)
    writes=[]
    def write(route):
        req=route.request
        writes.append((req.method,urlsplit(req.url).path.split('/api/v1/')[1],req.post_data_json))
        if '/me/requests/' in req.url:
            asked.add('301')
        route.fulfill(status=204)
    for pat in ('watchlist/**','me/requests/**','discovery'):
        page.route('**/api/v1/'+pat,write)
    try:
        for kind,media,label in (('movies','movie','Movie'),('tvshows','tv','Show')):
            writes.clear()
            asked.clear()
            page.goto('http://127.0.0.1:43337/#/tools/discover/'+kind)
            page.reload()
            page.get_by_role('heading',name='Explore').wait_for()
            owned=page.get_by_role('link',name=f'In library · Open {label} owned',exact=True).first
            owned.wait_for()
            assert not page.get_by_role('button',name=f'Add {label} wish').count()
            page.get_by_role('button',name=f'{label} wish · 2024',exact=True).first.hover()
            page.get_by_role('button',name=f'Request {label} wish',exact=True).first.click()
            page.locator('.poster-tile .library-status[data-status=requested]').first.wait_for()
            assert [(m,p) for m,p,_ in writes]==[('PUT',f'watchlist/{media}/301'),('PUT',f'me/requests/{media}/301')],writes
            assert writes[1][2]==({'season':-1} if media=='tv' else {}),writes
    finally:
        for pat in ('me','capabilities','for-you','recommendations/*','watch-providers/batch','movies/discover?*',
                    'tvshows/discover?*','me/library/status?*','watchlist/**','me/requests/**','discovery'):
            page.unroute('**/api/v1/'+pat)
        # Back to the real administrator session.
        page.goto('http://127.0.0.1:43337/#/')
        page.reload()
        page.get_by_label('Library overview').wait_for()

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


def png(width, height):
    import struct, zlib
    def chunk(kind, data):
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))
    rows = b''.join(b'\0' + b'\x80\x60\x40' * width for _ in range(height))
    return (b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 2, 0, 0, 0))
            + chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b''))

# Same shape as the server's placeholder: one intrinsic pixel, so tiles show their icon.
ARTWORK_PLACEHOLDER = ('<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1" '
                       'viewBox="0 0 1 1" preserveAspectRatio="none"><rect width="1" height="1" fill="#8884"/></svg>')

def check_artwork(page):
    """Library artwork loads only from Hamster, lazily, with reserved space, and never breaks."""
    from urllib.parse import parse_qs, urlsplit

    remote = {
        'movies': [f'https://image.tmdb.org/t/p/original/poster{n}.jpg' for n in range(4)],
        'albums': [f'https://coverartarchive.org/release-group/{n}/front' for n in range(4)],
    }
    asked, third_party = [], []
    mode = {'placeholder': False}
    def rows(section):
        def handler(route):
            row = route.fetch().json()[0]
            route.fulfill(json=[dict(row, id=row['id'] if n == 0 else f'00000000-0000-0000-0000-00000000a{n:03}',
                                     title=f'Artwork {n}', posterUrl=url, coverUrl=url)
                                for n, url in enumerate(remote[section])])
        return handler
    def artwork(route):
        query = parse_qs(urlsplit(route.request.url).query)
        asked.append((query['url'][0], query['size'][0]))
        if mode['placeholder']:
            route.fulfill(status=200, content_type='image/svg+xml', body=ARTWORK_PLACEHOLDER,
                          headers={'X-Artwork': 'placeholder', 'Cache-Control': 'no-store'})
        else:
            route.fulfill(status=200, content_type='image/png', body=png(12, 18),
                          headers={'Cache-Control': 'no-store'})
    def outside(route):
        third_party.append(route.request.url)
        route.abort()
    hosts = ('https://image.tmdb.org/**', 'https://coverartarchive.org/**',
             'https://covers.openlibrary.org/**', 'https://archive.org/**')
    for host in hosts:
        page.route(host, outside)
    page.route('**/api/v1/artwork?*', artwork)
    movies, albums = rows('movies'), rows('albums')
    page.route('**/api/v1/movies', movies)
    page.route('**/api/v1/albums', albums)
    original, start = page.viewport_size, page.url
    try:
        page.set_viewport_size(dict(width=1280, height=1600))
        for placeholder in (False, True):
            mode['placeholder'] = placeholder
            for section in ('movies', 'albums'):
                asked.clear()
                page.goto(f'http://127.0.0.1:43337/?qa=artwork-{int(placeholder)}#/{section}')
                page.locator('.movie .poster').nth(len(remote[section]) - 1).wait_for()
                # Settled: every tile shows either a finished image or its fallback icon.
                page.wait_for_function("""n => {
                    const tiles = [...document.querySelectorAll('.movie .poster')]
                    return tiles.length >= n && tiles.every(t => {
                        const img = t.querySelector('img')
                        return img ? img.complete : !!t.querySelector('svg')})}""",
                    arg=len(remote[section]))
                assert not third_party, third_party
                if placeholder:
                    # Upstream had nothing: every tile falls back to its media icon, none is blank.
                    assert page.locator('.movie .poster').evaluate_all("""tiles => tiles.every(t =>
                        !t.querySelector('img') && !!t.querySelector('svg'))"""), section
                    assert sorted(asked) == sorted((u, 'thumb') for u in remote[section]), asked
                    continue
                imgs = page.locator('.movie .poster img').evaluate_all("""imgs => imgs.map(i => ({
                    src: i.currentSrc || i.src, loading: i.getAttribute('loading'),
                    width: i.getAttribute('width'), height: i.getAttribute('height'),
                    natural: i.naturalWidth}))""")
                assert len(imgs) == len(remote[section]), (section, placeholder, imgs)
                for img in imgs:
                    url = urlsplit(img['src'])
                    assert url.netloc == '127.0.0.1:43337' and url.path == '/api/v1/artwork', img
                    assert img['loading'] == 'lazy' and img['width'] and img['height'], img
                    assert img['natural'] > 0, img
                # Square covers for music and 2:3 posters for films, so nothing shifts on load.
                ratio = {round(int(i['width']) / int(i['height']), 2) for i in imgs}
                assert ratio == ({1.0} if section == 'albums' else {0.67}), (section, imgs)
                assert sorted(asked) == sorted((u, 'thumb') for u in remote[section]), asked
                # A failed upstream still shows a tile, never a broken image.
                assert page.locator('.movie .poster').evaluate_all("""tiles => tiles.every(t => {
                    const img = t.querySelector('img')
                    return img ? img.complete && img.naturalWidth > 0 : !!t.querySelector('svg')})""")
        assert not third_party, third_party
    finally:
        page.unroute('**/api/v1/artwork?*', artwork)
        page.unroute('**/api/v1/movies', movies)
        page.unroute('**/api/v1/albums', albums)
        for host in hosts:
            page.unroute(host, outside)
        page.set_viewport_size(original)
        page.goto(start)
        page.locator('.movie').first.wait_for()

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
    check_browse_without_rate_limits(p)
    p.goto('http://127.0.0.1:43337/')
    p.get_by_label('Recently imported').wait_for()
    assert not p.locator('.home input[type=search], .home select:not(.home-tonight select)').count()
    p.get_by_role('heading', name='Tonight').wait_for()
    p.get_by_label('Time available').select_option('90')
    p.get_by_role('button', name='Reset filters').click()
    p.get_by_role('button', name='Customize', exact=True).click()
    p.get_by_role('button', name='Move Tonight up').click()
    p.get_by_role('button', name='Done', exact=True).click()
    assert p.locator('.home-rows').evaluate("e => e.innerText.indexOf('Tonight') < e.innerText.indexOf('Recently imported')")
    p.keyboard.press('Control+k')
    p.get_by_role('combobox', name='Find settings and pages').fill('Silver')
    p.get_by_role('option', name='Silver River Movie').wait_for()
    p.keyboard.press('Escape')
    assert not p.evaluate(r'''performance.getEntriesByType("resource").some(r=>
        /\/api\/v1\/(movies|tvshows|albums|artists|books|authors)(\?|$)/.test(r.name))''')
    p.get_by_role('button',name='Open navigation').click()
    p.locator('.nav-drawer').get_by_role('link', name='Library', exact=True).click()
    p.locator('.movie').first.click()
    summary=p.locator('.file-section summary').filter(has_text='Files')
    summary.wait_for()
    check_width(p)
    p.set_viewport_size({'width':320,'height':800})
    assert summary.evaluate('el=>el.scrollWidth<=el.clientWidth && el.clientHeight<60')
    assert 'Silver' not in summary.inner_text()
    assert p.locator('.detail-controls').evaluate('''controls=>Array.from(
        controls.querySelectorAll('button,a')).every(b=>b.scrollWidth<=b.clientWidth+1)''')
    check_width(p)
    p.set_viewport_size({'width':390,'height':844})
    p.get_by_role('button',name='More actions').click()
    p.locator('.item-tools').get_by_role('button',name='Find releases').wait_for()
    assert not p.locator('.item-tools').get_by_text('File links').count()
    p.keyboard.press('Escape')
    summary.click()
    p.get_by_text('Silver.River.2022.1080p.mkv',exact=True).wait_for()
    p.locator('.file-content .movie-versions').wait_for()
    file_row=p.locator('.file-content .media-links .file-row').first
    file_row.get_by_role('button',name='File actions').click()
    file_row.get_by_role('link',name='Download',exact=True).wait_for()
    assert not file_row.get_by_role('button',name='Remove file').count()
    p.keyboard.press('Escape')
    check_width(p)
    summary.click()
    p.locator('.file-content').wait_for(state='detached')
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
        p.locator('.library-toolbar').get_by_role('link', name=name, exact=True).click()
        assert not p.locator('.nav-drawer').is_visible()
        p.locator('.movie').first.wait_for()
    def check_detail(title):
        p.locator('dialog h3').get_by_text(title,exact=True).wait_for()
        check_width(p)
        assert p.evaluate('document.body.scrollWidth <= window.innerWidth')
    def multi_season(route):
        show = route.fetch().json()
        show['seasons'].append(dict(seasonNumber=2,episodes=[
            dict(episodeNumber=1,title='A New Day',overview='Back in the city.',hasFile=False)]))
        route.fulfill(json=show)
    p.route('**/api/v1/tvshows/*',multi_season)
    section('TV shows')
    p.locator('.movie').first.click()
    check_detail('Skyline')
    pilot=p.locator('dialog .entry').filter(has_text='Pilot')
    pilot.wait_for()
    p.get_by_role('button',name='Season 2').click()
    assert not pilot.count()
    p.get_by_role('button',name='A New Day').click()
    p.get_by_text('Back in the city.').wait_for()
    check_width(p)
    p.get_by_label('Search episodes').fill('S01E01')
    pilot.wait_for()
    p.unroute('**/api/v1/tvshows/*')
    p.get_by_role('button',name='Close',exact=True).click()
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
    assert sidebar.locator('nav a').all_text_contents() == [
        'Dashboard','Library','Watchlist','Calendar','Search','Activity','Settings']
    sidebar.get_by_role('link', name='Settings', exact=True).click()
    p.locator('.settings-overview .settings-fact').first.wait_for()
    p.get_by_role('button',name='Find settings and pages').click()
    finder=p.get_by_role('combobox',name='Find settings and pages')
    finder.fill('backups')
    finder.press('Enter')
    p.locator('a[href="#/tools/system/backups"][aria-current="page"]').wait_for()
    p.keyboard.press('Control+k')
    finder.fill('subtitles')
    finder.press('Enter')
    p.get_by_role('heading',name='Video playback').wait_for()
    sidebar.get_by_role('link', name='Quality', exact=True).click()
    p.get_by_text('Quality profiles',exact=True).wait_for()
    sidebar.get_by_text('Back to Hamster').click()
    p.locator('.movie').first.wait_for()
    check_setup(p)
    check_calendar(p)
    check_artwork(p)
    check_streaming(p)
    check_track_playback(p)
    check_auto_transcode(p)
    check_music_library(p)
    check_missing(p)
    check_activity(p)
    check_release_dialog(p)
    check_release_autosearch(p)
    check_episode_actions(p)
    check_season_requests(p)
    # The partial-failure scenario deliberately rejects one season request.
    errors.remove(('http://127.0.0.1:43337/api/v1/tvshows/00000000-0000-0000-0000-000000000003/season/5/request', 409))
    check_tv_removal(p)
    check_watched(p)
    check_request_approval(p)
    p.route('**/api/v1/settings/watch-providers?*',lambda route:route.fulfill(json={'providers':[]}))
    for slug in ('overview','watchlist','for-you','calendar','discover','releases','activity',
                 'activity/history','imports','review','tags','lists','settings','media',
                 'download-clients','users','quality','indexers','discovery','formats','naming',
                 'playback','versions','connections','prowlarr','integrations','system','account',
                 'missing','automation','storage'):
        p.goto('http://127.0.0.1:43337/#/tools/'+slug)
        p.wait_for_function("document.querySelector('.ws-body') && !document.querySelector('.ws-body').innerText.includes('Loading…')")
        p.wait_for_load_state('networkidle')
        assert p.locator('.ws-body').inner_text().strip(), slug
        assert p.locator('.ws-body').evaluate('el=>el.scrollWidth <= el.clientWidth+1'),slug
    p.set_viewport_size({'width':390,'height':844})
    check_discovery(p)
    # The stale-save scenario deliberately returns exactly one conflict.
    errors.remove(('http://127.0.0.1:43337/api/v1/watchlist/movie/414', 409))
    check_deck(p)
    check_library_status(p)
    check_member_request(p)
    p.get_by_role('button', name='Open navigation').click()
    p.keyboard.press('Escape')
    p.locator('.nav-drawer').wait_for(state='hidden')
    p.get_by_role('button', name='Open navigation').click()
    assert not errors,errors
    p.locator('.nav-drawer .account-trigger').click()
    p.locator('.nav-drawer').wait_for(state='hidden')
    modes=p.get_by_role('group',name='Display mode')
    modes.get_by_role('button',name='Dark').click()
    p.reload()
    modes.locator('button[aria-pressed=true]').filter(has_text='Dark').wait_for()
    assert p.locator('html').get_attribute('data-theme')=='dark'
    for mode in ('Light','System'):
        modes.get_by_role('button',name=mode).click()
        assert p.locator('html').get_attribute('data-theme')==mode.lower()
    assert not p.locator('header [aria-label^="Theme"]').count()
    p.get_by_role('button', name='Open navigation').click()
    p.locator('.nav-drawer').get_by_role('button', name='Sign out', exact=True).click()
    p.locator('[name=email]').wait_for()
    tmdb.shutdown()
    print('Browser smoke passed')
    browser.close()
