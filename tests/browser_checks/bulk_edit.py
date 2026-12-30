from browser_helpers import check_width

# Closing the sheet mid-download deliberately rejects one match.
EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/movies/00000000-0000-0000-0000-00000000c000/search', 409)]

def check_bulk_edit(page):
    """Select mode, ranges, the action bar for each library, and reviewed searches."""
    root='http://127.0.0.1:43337/'
    original, start = page.viewport_size, page.url
    ids=[f'00000000-0000-0000-0000-00000000c{n:03}' for n in range(6)]
    writable, admin = [True], [True]
    changes, searches = [], []
    held, waiting = [None], []
    def library(route):
        row=route.fetch().json()[0]
        # The last two titles have files, so a search must leave them out.
        route.fulfill(json=[dict(row,id=key,title=f'Title {n}',name=f'Title {n}',hasFile=n>3,
                                 requested=True,monitored=False) for n,key in enumerate(ids)])
    def bulk(route):
        body=route.request.post_data_json
        changes.append((route.request.url.split('/v1/')[1],body))
        route.fulfill(json=dict(processed=len(body['ids']),errors=[]))
    def tag(route):
        body=route.request.post_data_json
        changes.append((route.request.url.split('/v1/')[1],body))
        route.fulfill(json=dict(assigned=len(body['mediaIds']),skipped=0,first=None))
    def search(route):
        key,body=route.request.url.split('/')[-2],route.request.post_data_json
        searches.append((ids.index(key),body))
        if 'confirmToken' in body and key==held[0]: waiting.append(route)
        elif 'confirmToken' in body: route.fulfill(status=201,json=dict(found=True,grabbed=True))
        elif key==ids[1]: route.fulfill(json=dict(found=False,message='No eligible match.'))
        else: route.fulfill(json=dict(found=True,confirmToken='token-'+str(ids.index(key)),profile='HD',
            client=dict(name='Local client'),skippedIndexers=[],
            release=dict(title=f'Release.{ids.index(key)}.1080p',score=90,indexer='Local source',quality=dict(name='Web 1080p'))))
    def me(route):
        route.fulfill(json=dict(route.fetch().json(),isAdmin=admin[0]))
    routes={
        'capabilities':lambda r:r.fulfill(json=dict(r.fetch().json(),writable=writable[0])),
        'me':me,
        'qualityprofiles':lambda r:r.fulfill(json=[dict(id='p1',name='HD',mediaType='movies'),
                                                  dict(id='p2',name='Lossless',mediaType='music')]),
        'tags':lambda r:r.fulfill(json=[dict(id='t1',name='Family',mediaCount=0)]),
        'tags/*/bulk-*':tag, '*/bulk':bulk, 'movies/*/search':search,
        'movies':library, 'albums':library, 'artists':library, 'books?library=1':library,
    }
    for path,handler in routes.items():
        page.route('**/api/v1/'+path,handler)
    select=page.get_by_role('button',name='Select',exact=True)
    bar=page.get_by_role('group',name='Bulk actions')
    action=lambda name:bar.get_by_role('button',name=name,exact=True)
    cards=page.locator('.movie')
    def picked():
        return [card.get_attribute('aria-pressed')=='true' for card in cards.all()]
    def visit(section,query):
        page.goto(root+'?qa='+query+'#/'+section)
        cards.nth(5).wait_for()
    try:
        # Neither members nor a read-only server get bulk actions.
        for query,admin[0],writable[0] in (('member',False,True),('readonly',True,False)):
            visit('movies','bulk-'+query)
            page.wait_for_load_state('networkidle')
            assert not select.count(), query
        admin[0]=writable[0]=True
        for width in (1280,390,320):
            page.set_viewport_size(dict(width=width,height=844))
            visit('movies',f'bulk-{width}')
            select.click()
            assert action('Follow').is_disabled()
            # A click toggles instead of opening, and shift extends from the last one.
            cards.nth(1).click()
            assert not page.locator('dialog[open]').count()
            cards.nth(3).click(modifiers=['Shift'])
            assert picked()==[False,True,True,True,False,False]
            cards.nth(2).click(modifiers=['Shift'])
            assert picked()==[False,True,False,False,False,False]
            page.get_by_role('button',name='Select all 6').click()
            assert all(picked())
            page.evaluate('scrollTo(0,0)')
            box=bar.bounding_box()
            assert box['y']+box['height'] <= 844, box
            assert page.evaluate('document.body.scrollWidth <= innerWidth')
            assert bar.locator('.bulk-actions button').evaluate_all('els=>els.every(e=>e.scrollWidth<=e.clientWidth+1)')
            # Escape closes an open menu first, then ends the selection.
            action('Tags').click()
            page.get_by_role('button',name='Add tag Family').wait_for()
            page.keyboard.press('Escape')
            assert bar.is_visible()
            page.keyboard.press('Escape')
            bar.wait_for(state='detached')
            assert select.evaluate('el=>el===document.activeElement')
        page.set_viewport_size(dict(width=1280,height=844))
        select.click()
        cards.nth(0).click()
        cards.nth(4).click()
        action('Follow').click()
        bar.get_by_text('Following 2 movies').wait_for()
        action('Unfollow').click()
        bar.get_by_text('Unfollowed 2 movies').wait_for()
        action('Quality profile').click()
        page.get_by_role('button',name='HD',exact=True).wait_for()
        assert not page.get_by_role('button',name='Lossless').count()
        page.get_by_role('button',name='HD',exact=True).click()
        bar.get_by_text('Set “HD” for 2 movies').wait_for()
        action('Tags').click()
        page.get_by_role('button',name='Add tag Family').click()
        bar.get_by_text('Added “Family” to 2 movies').wait_for()
        chosen=[ids[0],ids[4]]
        assert changes==[
            ('movies/bulk',dict(ids=chosen,action='monitor')),
            ('movies/bulk',dict(ids=chosen,action='unmonitor')),
            ('movies/bulk',dict(ids=chosen,action='updateQualityProfile',qualityProfileId='p1')),
            ('tags/t1/bulk-assign',dict(mediaType='movie',mediaIds=chosen))], changes
        # Titles hidden by a filter stay untouched.
        changes.clear()
        page.get_by_label('Search movies').fill('Title 4')
        bar.get_by_text('1 selected').wait_for()
        action('Follow').click()
        bar.get_by_text('Following 1 movie',exact=True).wait_for()
        assert changes==[('movies/bulk',dict(ids=[ids[4]],action='monitor'))], changes
        page.get_by_label('Search movies').fill('')
        # A search leaves out titles with files and sends nothing until it is confirmed.
        page.get_by_role('button',name='Select all 6').click()
        bar.get_by_role('button',name='Find matches').click()
        sheet=page.get_by_role('dialog',name='Find matches')
        sheet.get_by_text('Checked 4. Review').wait_for()
        check_width(page)
        assert searches==[(n,dict(skipPaused=True)) for n in range(4)], searches
        sheet.get_by_text('No eligible match.').wait_for()
        searches.clear()
        sheet.get_by_role('button',name='Download match for Title 0').click()
        sheet.get_by_text('Added to queue').wait_for()
        assert searches==[(0,dict(confirmToken='token-0'))], searches
        sheet.get_by_role('button',name='Download all 2').click()
        sheet.locator('li .complete').nth(2).wait_for()
        assert searches[1:]==[(n,dict(confirmToken=f'token-{n}')) for n in (2,3)], searches
        page.keyboard.press('Escape')
        sheet.wait_for(state='detached')
        assert bar.is_visible()
        # Closing while sending finishes that title and leaves the rest alone. The
        # sheet stays for a failure, and goes once the title was sent.
        held[0]=ids[0]
        bar.get_by_role('button',name='Find matches').click()
        sheet.get_by_text('Checked 4. Review').wait_for()
        searches.clear()
        sheet.get_by_role('button',name='Download all 3').click()
        sheet.get_by_text('Sending').wait_for()
        page.keyboard.press('Escape')
        sheet.get_by_text('Closing after this download').wait_for()
        waiting.pop().fulfill(status=409,json=dict(error='Preview changed.'))
        sheet.get_by_text('Preview changed.').wait_for()
        held[0]=ids[2]
        sheet.get_by_role('button',name='Download all 2').click()
        sheet.get_by_text('Sending').wait_for()
        sheet.get_by_role('button',name='Close').click()
        sheet.get_by_text('Closing after this download').wait_for()
        waiting.pop().fulfill(status=201,json=dict(found=True,grabbed=True))
        sheet.wait_for(state='detached')
        assert searches==[(n,dict(confirmToken=f'token-{n}')) for n in (0,2)], searches
        held[0]=ids[0]
        # A second close does not wait, and still sends nothing more.
        bar.get_by_role('button',name='Find matches').click()
        sheet.get_by_text('Checked 4. Review').wait_for()
        searches.clear()
        sheet.get_by_role('button',name='Download all 3').click()
        sheet.get_by_text('Sending').wait_for()
        page.keyboard.press('Escape')
        page.keyboard.press('Escape')
        sheet.wait_for(state='detached')
        waiting.pop().fulfill(status=201,json=dict(found=True,grabbed=True))
        page.wait_for_timeout(200)
        assert searches==[(0,dict(confirmToken='token-0'))], searches
        held[0]=None
        # Albums are requested, artists followed.
        changes.clear()
        visit('albums','bulk-albums')
        select.click()
        cards.nth(0).click()
        assert not action('Follow').count() and not action('Quality profile').count()
        action('Request').click()
        bar.get_by_text('Requested 1 album').wait_for()
        visit('artists','bulk-artists')
        select.click()
        cards.nth(0).click()
        assert not bar.get_by_role('button',name='Find matches').count()
        action('Quality profile').click()
        page.get_by_role('button',name='Lossless').click()
        bar.get_by_text('Set “Lossless” for 1 artist').wait_for()
        assert [path for path,_ in changes]==['albums/bulk','artists/bulk'], changes
        # Books without a request or a file leave the list, so clearing asks first.
        changes.clear()
        visit('books','bulk-books')
        select.click()
        cards.nth(0).click()
        asked=[]
        page.once('dialog',lambda d:(asked.append(d.message),d.dismiss()))
        action('Clear request').click()
        assert '1 book without a file' in asked[0], asked
        assert not changes, changes
        page.once('dialog',lambda d:d.accept())
        action('Clear request').click()
        bar.get_by_text('Cleared the request for 1 book').wait_for()
        assert changes==[('books/bulk',dict(ids=[ids[0]],action='unrequest'))], changes
    finally:
        for path,handler in routes.items():
            page.unroute('**/api/v1/'+path,handler)
        page.set_viewport_size(original)
        page.goto(start)
        page.locator('.movie').first.wait_for()
