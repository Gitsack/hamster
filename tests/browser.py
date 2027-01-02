"""Optional Chromium pass run inside smoke.mjs before it removes the fixtures.

This file signs in, walks through the library and signs out. Everything else lives in
browser_checks/: a file NAME.py defines check_NAME(page) and is picked up by itself.
Each check gets its own signed-in browser context, open on the movie library at
1280x845, so checks share no routes or page state and their order does not matter.
The app has already cached its capabilities by then, so a check that mocks them must
load a new document (goto /?qa=NAME#/... or reload). A check that provokes
a failed response lists it in EXPECTED_ERRORS as (url, status).
"""
import importlib
import os
import time
from pathlib import Path
from playwright.sync_api import sync_playwright

from browser_helpers import TIMEOUT, check_width

BASE = 'http://127.0.0.1:43337/'

def load_checks():
    names = sorted(f.stem for f in (Path(__file__).parent / 'browser_checks').glob('*.py'))
    assert names, 'No browser checks found'
    modules = [(name, importlib.import_module('browser_checks.' + name)) for name in names]
    return [(name, getattr(module, 'check_' + name), getattr(module, 'EXPECTED_ERRORS', []))
            for name, module in modules]

def watch_errors(page):
    errors = []
    page.set_default_timeout(TIMEOUT)
    page.on('pageerror', lambda e: errors.append(str(e)))
    page.on('response', lambda r: errors.append((r.url, r.status)) if r.status >= 400 and not r.url.endswith('/me') else None)
    return errors

def run_check(browser, state, name, check, expected):
    context = browser.new_context(storage_state=state, viewport={'width': 1280, 'height': 845})
    page = context.new_page()
    errors = watch_errors(page)
    page.goto(BASE + '#/movies')
    page.locator('.movie').first.wait_for()
    check(page)
    for error in expected:
        errors.remove(error)
    assert not errors, (name, errors)
    context.close()

checks = load_checks()

with sync_playwright() as pw:
    browser=pw.chromium.launch(executable_path=os.getenv('CHROMIUM_PATH'))
    p=browser.new_page(viewport={'width':390,'height':844})
    errors=watch_errors(p)
    p.goto('http://127.0.0.1:43337/')
    p.locator('[name=email]').fill(os.environ['TEST_EMAIL'])
    p.locator('[name=password]').fill(os.environ['TEST_PASSWORD'])
    p.locator('form .primary').click()
    p.get_by_label('Library overview').wait_for()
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
    p.get_by_role('combobox', name='Search Hamster').fill('Silver')
    p.get_by_role('option', name='Silver River Movie · 2022 Available').wait_for()
    p.keyboard.press('Escape')
    assert not p.evaluate(r'''performance.getEntriesByType("resource").some(r=>
        /\/api\/v1\/(movies|tvshows|albums|artists|books|authors)(\?|$)/.test(r.name))''')
    p.get_by_role('button',name='More',exact=True).click()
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
    p.get_by_role('button', name='Filters', exact=True).click()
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
    p.get_by_role('button',name='Search Hamster').click()
    finder=p.get_by_role('combobox',name='Search Hamster')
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
    state = p.context.storage_state()
    for name, check, expected in checks:
        # Named before it runs, so the log shows which check was open if the pass times out.
        print(f'{name} ', end='', flush=True)
        started = time.monotonic()
        run_check(browser, state, name, check, expected)
        print(f'{time.monotonic() - started:.1f} s', flush=True)
    p.set_viewport_size({'width':390,'height':844})
    p.get_by_role('button', name='More', exact=True).click()
    p.keyboard.press('Escape')
    p.locator('.nav-drawer').wait_for(state='hidden')
    p.get_by_role('button', name='More', exact=True).click()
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
    p.get_by_role('button', name='More', exact=True).click()
    p.locator('.nav-drawer').get_by_role('button', name='Sign out', exact=True).click()
    p.locator('[name=email]').wait_for()
    print(f'Browser smoke passed with {len(checks)} checks')
    browser.close()
