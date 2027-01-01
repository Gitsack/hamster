import io
import wave

from browser_helpers import wait_shown
from epub_helpers import BOOK, VISIBLE, EpubLibrary, reader_of
from player_helpers import ranged, saved_queue

def check_report_problem(page):
    """Anyone reports a problem in a few steps. Administrators answer, members see only their own."""
    from urllib.parse import parse_qs, urlsplit

    original=page.viewport_size
    show='00000000-0000-0000-0000-0000000000d1'
    episode='00000000-0000-0000-0000-0000000000d2'
    track='00000000-0000-0000-0000-0000000000d3'
    base='http://127.0.0.1:43337/?qa=report'
    # Artwork is off, and a season has one playable and one missing episode.
    series=dict(id=show,title='Harbor Lights',year=2024,episodeCount=3,downloadedEpisodeCount=2,seasons=[dict(seasonNumber=1,episodes=[
        dict(id=episode,episodeNumber=1,title='Arrival',hasFile=True),
        dict(id=episode[:-1]+'4',episodeNumber=2,title='Fog',hasFile=True),
        dict(id=episode[:-1]+'5',episodeNumber=3,title='Lost',hasFile=False)])])
    admin=[False]
    sent,answers,asked,reports=[],[],[],[]
    def report(n,reason,part=None,**values):
        return dict(dict(id='r'+str(n),section='tvshows',itemId=show,partId=part and episode,title='Harbor Lights',
            partTitle=part,reason=reason,note=None,createdAt='2026-12-28T10:00:00Z',resolvedAt=None,reply=None,
            kind=None,cover=None,inLibrary=True,hasFile=True),**values)
    def mock(route):
        url=urlsplit(route.request.url)
        path=url.path.removeprefix('/api/v1/')
        body=route.request.post_data_json if route.request.method=='POST' else None
        if path=='me':
            return route.fulfill(json=dict(id='00000000-0000-0000-0000-0000000000d0',email='sam@example.test',
                fullName='Sam',isAdmin=admin[0]))
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['movies','tv','music','books']))
        if path=='tvshows':
            return route.fulfill(json=[series])
        if path=='tvshows/'+show:
            return route.fulfill(json=series)
        if path=='playback/stream/'+track:
            return ranged('audio/wav',audio.getvalue())(route)
        if path=='activity/counts':
            return route.fulfill(json=dict(active=0,importing=0,failed=0,failedRoutine=0,archived=0,
                stuckImporting=0,unmatchedPending=0,unreachable=[]))
        if path=='reports' and body:
            merged=body in sent
            sent.append(body)
            return route.fulfill(json=dict(merged=merged))
        if path=='me/reports':
            asked.append(path)
            return route.fulfill(json=dict(items=reports,total=len(reports)))
        if path=='reports':
            asked.append(path)
            closed=parse_qs(url.query)['resolved'][0]=='true'
            rows=[dict(r,reporter=r.get('reporter','Sam')) for r in reports if bool(r['resolvedAt'])==closed]
            return route.fulfill(json=dict(items=rows,total=len(rows)))
        if path=='reports/count':
            asked.append(path)
            return route.fulfill(json=dict(open=len({(r['itemId'],r['partId']) for r in reports if not r['resolvedAt']})))
        if path in ('reports/resolve','reports/reopen'):
            answers.append((path,body))
            for r in reports:
                if r['id'] in body['ids']:
                    done=path.endswith('resolve')
                    r.update(resolvedAt='2026-12-28T12:00:00Z' if done else None,resolvedBy='Ada' if done else None)
                    if done: r['reply']=body['reply'] or None
            return route.fulfill(status=204)
        return route.fallback()
    def fits():
        assert page.locator('.report-main').evaluate_all('els=>els.every(e=>e.scrollWidth<=e.clientWidth)')
        assert page.evaluate('document.body.scrollWidth<=innerWidth'),(page.url,page.viewport_size)

    audio=io.BytesIO()
    with wave.open(audio,'wb') as output:
        output.setparams((1,1,8000,0,'NONE','uncompressed'))
        output.writeframes(bytes([128])*8000*60)
    form=page.locator('.report-dialog')
    page.route('**/api/v1/**',mock)
    try:
        # A member on a phone: open, pick a reason, send.
        page.set_viewport_size(dict(width=390,height=844))
        page.goto(base+'#/tvshows/'+show)
        opener=page.get_by_role('button',name='Report a problem')
        opener.click()
        form.get_by_role('heading',name='Report a problem').wait_for()
        send=form.get_by_role('button',name='Send report')
        assert send.is_disabled()
        # Only episodes that are there can be pointed at.
        assert form.locator('option').all_text_contents()==['The whole show','E1 · Arrival','E2 · Fog']
        form.get_by_text('Episodes are missing').click()
        form.get_by_role('combobox').select_option(episode)
        assert not form.get_by_text('Episodes are missing').count() and send.is_disabled()
        for width in (390,320):
            page.set_viewport_size(dict(width=width,height=844))
            assert form.evaluate('e=>e.scrollWidth<=e.clientWidth')
            assert all(h>=44 for h in form.locator('fieldset label').evaluate_all(
                'els=>els.map(e=>e.getBoundingClientRect().height)'))
        form.get_by_text('Bad or missing subtitles').click()
        send.click()
        form.get_by_text('Thanks! An administrator will take a look.').wait_for()
        assert sent==[dict(section='tvshows',id=show,partId=episode,reason='subtitles',note='')],sent
        form.get_by_role('button',name='Done').click()
        form.wait_for(state='detached')

        # The same by keyboard. A repeat says so instead of adding another.
        page.set_viewport_size(dict(width=1280,height=845))
        opener.focus()
        page.keyboard.press('Enter')
        form.get_by_role('combobox').select_option(episode)
        form.get_by_label('Won’t play').focus()
        page.keyboard.press('ArrowDown')
        page.keyboard.press('ArrowDown')
        assert form.get_by_label('Bad or missing subtitles').is_checked()
        page.keyboard.press('Tab')
        page.keyboard.press('Tab')
        page.keyboard.press('Enter')
        form.get_by_text('You had already reported this').wait_for()
        page.keyboard.press('Enter')
        form.wait_for(state='detached')
        assert opener.evaluate('e=>e===document.activeElement')
        # Escape closes the form and leaves the title open.
        page.keyboard.press('Enter')
        form.wait_for()
        page.keyboard.press('Escape')
        form.wait_for(state='detached')
        assert opener.is_visible() and len(sent)==2

        # A member's own list has the answers, and no tools or count.
        reports[:]=[report(1,'subtitles','S01E01 · Arrival',note='Ten seconds late.'),
                    report(2,'missing',resolvedAt='2026-12-28T12:00:00Z',reply='They are in now.')]
        for width in (1280,390,320):
            page.set_viewport_size(dict(width=width,height=845))
            page.goto(base+str(width)+'#/tools/activity/reports')
            rows=page.locator('.report')
            rows.first.wait_for()
            assert rows.count()==2
            fits()
        assert page.get_by_role('link',name='My reports').get_attribute('aria-current')=='page'
        rows.nth(0).get_by_text('Waiting for an answer').wait_for()
        rows.nth(1).get_by_text('They are in now.').wait_for()
        assert not page.locator('.report-actions, .open-reports').count()
        assert set(asked)=={'me/reports'},asked

        # An administrator has one entry for each problem, whoever reported it.
        admin[0]=True
        reports[:]=[report(1,'subtitles','S01E01 · Arrival',note='Ten seconds late.'),
                    report(2,'audio','S01E01 · Arrival',reporter='Alex'),report(3,'details')]
        for width in (320,390,1280):
            page.set_viewport_size(dict(width=width,height=845))
            page.goto(base+'admin'+str(width)+'#/tools/activity/reports')
            wait_shown(rows.first)
            assert rows.count()==2
            fits()
        page.locator('.desktop-sidebar .open-reports').get_by_text('2').wait_for()
        first,second=rows.nth(0),rows.nth(1)
        assert first.locator('.report-lines li').count()==2
        for text in ('Ten seconds late.','Alex','S01E01 · Arrival'):
            assert text in first.inner_text(),text
        assert first.locator('.report-actions').first.locator('button, a').all_inner_texts()==[
            'Find releases','Files','Resolve']
        assert second.locator('.report-actions').first.locator('button, a').all_inner_texts()==[
            'Refresh metadata','Edit','Resolve']
        first.get_by_role('button',name='Another problem with this title').click()
        assert second.evaluate('e=>e===document.activeElement')
        first.get_by_role('button',name='Resolve').click()
        first.get_by_label('Reply to Sam, Alex (optional)').fill('Found a better copy.')
        assert not answers
        first.get_by_role('button',name='Mark as resolved').click()
        page.get_by_text('Marked as resolved.').wait_for()
        assert answers==[('reports/resolve',dict(ids=['r1','r2'],reply='Found a better copy.'))],answers
        page.locator('.desktop-sidebar .open-reports').get_by_text('1').wait_for()
        page.get_by_role('link',name='Resolved',exact=True).click()
        rows.filter(has_text='Found a better copy.').wait_for()
        assert not page.get_by_text('Marked as resolved.').count()
        rows.first.get_by_role('button',name='Reopen').click()
        page.get_by_text('Nothing resolved yet').wait_for()
        assert answers[-1]==('reports/reopen',dict(ids=['r1','r2']))
        page.get_by_role('link',name='Open',exact=True).click()
        rows.nth(1).wait_for()

        # In the player the form names the file, and typing does not reach the shortcuts.
        page.goto(base+'player#/movies')
        page.locator('.movie').first.wait_for()
        saved_queue(page,dict(src='/api/v1/playback/stream/'+track,kind='audio',title='Low Tide',
            subtitle='Eli Cole',duration=60))
        page.locator('.player').get_by_role('button',name='Report a problem').click()
        form.get_by_label('Something else').check()
        note=form.get_by_label('What happened?')
        note.click()
        page.keyboard.type('m k p')
        assert note.input_value()=='m k p'
        assert page.evaluate("(m=>!m.paused&&!m.muted)(document.querySelector('.player audio'))")
        form.get_by_role('button',name='Send report').click()
        form.get_by_role('button',name='Done').click()
        assert sent[-1]==dict(playing=dict(kind='stream',id=track),reason='other',note='m k p'),sent[-1]
        for width in (390,320):
            page.set_viewport_size(dict(width=width,height=844))
            boxes=page.locator('.player .deck :is(button, label)').evaluate_all(
                'els=>els.map(e=>e.getBoundingClientRect()).map(b=>[b.left,b.right])')
            assert all(left>=0 and right<=width for left,right in boxes),boxes
        page.get_by_role('button',name='Close player').click()

        # In an ebook, too: every control fits beside the title, and typing turns no page.
        library=EpubLibrary()
        page.route('**/api/v1/**',library.handle)
        page.route('**/api/v1/reports',mock)
        page.route('**/api/v1/me/reports',mock)
        page.goto(base+'ebook#/books/'+BOOK+'?read')
        reader=reader_of(page)
        for width in (320,390):
            page.set_viewport_size(dict(width=width,height=844))
            boxes=reader.locator('.reader-bar').first.locator('button, .reader-title').evaluate_all(
                'els=>els.map(e=>e.getBoundingClientRect()).map(b=>[b.left,b.right])')
            assert all(left>=0 and right-left>=32 and right<=width for left,right in boxes),boxes
            assert all(a[1]<=b[0] for a,b in zip(boxes,boxes[1:])),boxes
        reader_of(page)
        before=page.evaluate(VISIBLE)
        reader.get_by_role('button',name='Report a problem').click()
        form.get_by_label('Hard to read').check()
        note=form.get_by_label('Anything to add? (optional)')
        note.click()
        page.keyboard.type('a b')
        page.keyboard.press('ArrowLeft')
        page.keyboard.press('PageDown')
        assert note.input_value()=='a b' and page.evaluate(VISIBLE)==before
        page.keyboard.press('Escape')
        form.wait_for(state='detached')
        assert reader.is_visible()
        reader.get_by_role('button',name='Report a problem').click()
        form.get_by_label('Won’t open').check()
        form.get_by_role('button',name='Send report').click()
        form.get_by_text('Thanks!').wait_for()
        assert sent[-1]==dict(section='books',id=BOOK,partId=None,reason='wont_play',note=''),sent[-1]
        page.unroute('**/api/v1/**',library.handle)
        page.unroute('**/api/v1/reports',mock)
        page.unroute('**/api/v1/me/reports',mock)
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)
