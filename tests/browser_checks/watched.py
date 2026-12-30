from playwright.sync_api import expect

from browser_helpers import check_width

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
        if path=='user/next':
            last=max((int(e[1:]) for e in seen['episode']),default=0)
            return route.fulfill(json=[dict(id=f'f{n}',itemId=show,kind='episode',section='tvshows',title=f'Part {n}',
                show='Harbor Lights',seasonNumber=1,episodeNumber=n,at='2026-01-01T00:00:00Z',start=0,transcode=False,
                hidden=False) for n in (2,3) if last and n==last+1])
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
            guide.get_by_text('Nothing new after S01E04').wait_for()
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

            # Episode 6 is due today without a file. A season mark skips it, but clears an earlier mark on it.
            today=dict(id='e6',episodeNumber=6,title='Part 6',hasFile=False,airDate='2026-01-01',daysUntil=0)
            series['seasons'][0]['episodes']=episodes+[today]
            seen['episode'].clear()
            page.goto(base+'?qa=today-'+str(size['width'])+'#/tvshows/'+show)
            why='not on disk and may not have aired yet.'
            def told(action,text):
                # The same words on screen and for a screen reader, before the button is used.
                expect(button('Mark Season 1 '+action)).to_have_accessible_description(text)
                assert guide.get_by_text(text,exact=True).is_visible()
                check_width(page)
            told('watched','Mark watched skips S01E05, S01E06: '+why)
            button('Mark Season 1 watched').click()
            told('unwatched','Still unwatched: S01E05, S01E06, '+why)
            assert writes[-1]['ids']==['e1','e2','e3','e4'],writes
            assert not button('Mark S01E06 watched').count()
            seen['episode'].add('e6')
            page.goto(base+'?qa=earlier-'+str(size['width'])+'#/tvshows/'+show)
            button('Mark S01E06 unwatched').wait_for()
            told('unwatched','Mark unwatched also clears S01E06. Still unwatched: S01E05, '+why)
            button('Mark Season 1 unwatched').click()
            button('Mark Season 1 watched').wait_for()
            assert writes[-1]==dict(kind='episode',ids=['e1','e2','e3','e4','e6'],watched=False),writes
            # A season with nothing to mark has no season button. An early mark still has its own.
            series['seasons'][0]['episodes']=[today]
            seen['episode'].add('e6')
            page.goto(base+'?qa=skipped-'+str(size['width'])+'#/tvshows/'+show)
            button('Mark S01E06 unwatched').click()
            guide.get_by_text('S01E06 · Jan 1, 2026 · Airs today',exact=True).wait_for()
            assert writes[-1]==dict(kind='episode',ids=['e6'],watched=False),writes
            assert not guide.locator('.watched-toggle, .watched-note').count()
            series['seasons'][0]['episodes']=episodes+[today]
            # The file arrives, so the season mark and its own button both cover it.
            today.update(hasFile=True,episodeFileId='f6')
            page.goto(base+'?qa=arrived-'+str(size['width'])+'#/tvshows/'+show)
            button('Mark S01E06 watched').click()
            button('Mark S01E06 unwatched').wait_for()
            assert writes[-1]['ids']==['e6'],writes
            button('Mark Season 1 watched').click()
            button('Mark Season 1 unwatched').wait_for()
            assert writes[-1]['ids']==['e1','e2','e3','e4','e6'],writes
            check_width(page)
            series['seasons'][0]['episodes']=episodes
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)
