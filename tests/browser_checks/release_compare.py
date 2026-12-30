from browser_helpers import check_width

EXPECTED_ERRORS=[('http://127.0.0.1:43337/api/v1/movies/00000000-0000-0000-0000-000000000001/search',409)]
GIB=1024**3
FILMS=[dict(id=f'00000000-0000-0000-0000-00000000000{n}',title=title,year=2022,hasFile=False,requested=True)
       for n,title in ((1,'Silver River'),(2,'Quiet Field'))]

def release(name,gib,grabs,age=30,**extra):
    from datetime import datetime,timedelta,timezone
    published=(datetime.now(timezone.utc)-timedelta(days=age)).strftime('%a, %d %b %Y %H:%M:%S +0000')
    row=dict(title=name,token=name,protocol='usenet',indexer='NewsHarbor',size=gib and int(gib*GIB),
             grabs=grabs,seeders=None,published=published,score=1000,accepted=True,rejections=[],customFormats=[],
             quality=dict(name='Web 1080p',resolution='1080p',codec='x264',hdr=None,audioCodec='AAC',languages=[]))
    return row|extra

RIVER=[
    release('Silver.River.2022.1080p.BluRay.x265',9.4,1204,score=1055,customFormats=[dict(name='HEVC',score=30)]),
    release('Silver.River.2022.1080p.WEB-DL',6.1,97,score=1024),
    release('Silver.River.2022.1080p.WEBRip',2.2,None,score=1006),
    release('Silver.River.2022.1080p.WEB-SWARM',5.8,0,score=995,protocol='torrent',indexer='TorrentPier',seeders=41),
    release('Silver.River.2022.720p.WEB',None,310,score=0,accepted=False,rejections=['Web 720p is disabled in this profile'],
            quality=dict(name='Web 720p',resolution='720p',codec='x264',hdr=None,audioCodec=None,languages=[])),
]
CLIENTS=[dict(id='sab',name='SABnzbd',protocol='usenet'),dict(id='qbit',name='qBittorrent',protocol='torrent')]

def answer(rows,skipped=(),sources=2):
    return dict(sources=sources,skippedIndexers=list(skipped),results=rows,clients=CLIENTS,profile='HD-1080p',hasFile=False)

def short(name):
    return name.replace('Silver.River.2022.','')

def check_release_compare(page):
    from urllib.parse import urlsplit

    river,quiet=(film['id'] for film in FILMS)
    reply={}
    posts=[]
    held=[]
    def mock(route):
        path=urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['movies']))
        if path=='movies':
            return route.fulfill(json=FILMS)
        if path.startswith('movies/') and path.count('/')==2:
            if route.request.method=='POST':
                posts.append((path,route.request.post_data_json))
            data=reply[path]
            if data=='conflict':
                return route.fulfill(status=409,json=dict(error='This item has a file.'))
            if data=='hold':
                return held.append(route)
            return route.fulfill(json=data)
        return route.fallback()

    dialog=page.locator('dialog.release-dialog')
    def press(name):
        dialog.get_by_role('button',name=name,exact=True).click()
    def names():
        return [short(text) for text in dialog.locator('.release-item strong').all_inner_texts()]
    def start(title,size,theme):
        page.set_viewport_size(size)
        page.emulate_media(color_scheme=theme)
        page.goto('http://127.0.0.1:43337/?qa=compare'+theme+'#/movies')
        page.get_by_role('button',name='Find releases for '+title).click()

    page.route('**/api/v1/**',mock)
    original=page.viewport_size
    try:
        reply['movies/'+river+'/releases']=answer(RIVER,['SlowDock'])
        reply['movies/'+river+'/search']=dict(found=True,confirmToken='ok',client=dict(name='SABnzbd'),profile='HD-1080p',
            release=RIVER[1],runnerUp=RIVER[0],sources=2,considered=5,eligible=4,reasons=[],skippedIndexers=['SlowDock'])
        by_grabs=['1080p.BluRay.x265','720p.WEB','1080p.WEB-DL','1080p.WEB-SWARM','1080p.WEBRip']
        for size,theme in ((dict(width=1280,height=845),'light'),(dict(width=375,height=812),'dark')):
            phone=size['width']<700
            start('Silver River',size,theme)
            dialog.get_by_role('button',name='Confirm download').wait_for()
            assert posts==[('movies/'+river+'/search',{})],posts
            press('All releases')
            dialog.locator('.release-item').first.wait_for()
            ranked=names()
            sort=dialog.get_by_label('Sort releases')
            sort.select_option('grabs')
            assert names()==by_grabs,names()
            dialog.get_by_text('1 without reported grabs comes last.').wait_for()
            # Zero is a number. Unknown stays last in both directions.
            press('Sort direction: Most first')
            assert names()==['1080p.WEB-SWARM','1080p.WEB-DL','720p.WEB','1080p.BluRay.x265','1080p.WEBRip'],names()
            if not phone:
                column=dialog.get_by_role('button',name='Sort by size')
                column.focus()
                page.keyboard.press('Enter')
                assert names()[0]=='1080p.BluRay.x265' and names()[-1]=='720p.WEB',names()
                assert sort.input_value()=='size' and column.get_attribute('aria-pressed')=='true'
                page.keyboard.press('Space')
                assert names()[0]=='1080p.WEBRip' and names()[-1]=='720p.WEB',names()
            else:
                assert not dialog.get_by_label('Resolution').is_visible()
                press('Filters')
            dialog.get_by_label('Resolution').select_option('1080p')
            press('Matches only')
            dialog.get_by_text('4 of 5 releases').wait_for()
            check_width(page)
            press('Reset')
            assert names()==ranked and sort.input_value()=='best'
            assert not dialog.get_by_role('button',name='Reset',exact=True).count()

            # A match, its reasons and the list survive a change of tabs. Nothing is sent.
            sort.select_option('grabs')
            press('Download '+RIVER[0]['title'])
            assert dialog.get_by_role('button',name='Cancel').evaluate('b=>b===document.activeElement')
            press('Best match')
            best=dialog.get_by_label('Best match',exact=True).last
            for text in ('Meets every rule of HD-1080p','97 grabs. The next best has 1,204',
                         'SlowDock did not answer, so a better release may exist','Sends to SABnzbd'):
                best.get_by_text(text).wait_for()
            check_width(page)
            press('Compare all releases')
            assert names()==by_grabs and sort.input_value()=='grabs'
            dialog.get_by_role('button',name='Add to queue').wait_for()
            press('Best match')
            dialog.get_by_role('button',name='Confirm download').wait_for()
            assert posts==[('movies/'+river+'/search',{})],posts
            posts.clear()
            page.keyboard.press('Escape')
            dialog.wait_for(state='detached')

            # No match: say why, and lead back to the list.
            reply['movies/'+quiet+'/releases']=answer([RIVER[4]])
            reply['movies/'+quiet+'/search']=dict(found=False,sources=2,considered=5,eligible=0,profile='HD-1080p',skippedIndexers=[],
                reasons=[dict(reason='Web 720p is disabled in this profile',count=5)],
                closest=[dict(RIVER[4],token=None,reason='Web 720p is disabled in this profile')])
            page.get_by_role('button',name='Find releases for Quiet Field').click()
            dialog.get_by_role('heading',name='No release qualifies').wait_for()
            dialog.get_by_text('5 releases were found, but none can be downloaded with HD-1080p.').wait_for()
            dialog.get_by_role('heading',name='Closest alternatives').wait_for()
            check_width(page)
            press('Compare all releases')
            dialog.get_by_role('button',name='Download '+RIVER[4]['title']).wait_for()
            posts.clear()
            page.keyboard.press('Escape')
            dialog.wait_for(state='detached')

        # A slow answer for one title never shows under the next.
        reply['movies/'+river+'/releases']='hold'
        page.get_by_role('button',name='Find releases for Silver River').click()
        press('All releases')
        dialog.get_by_text('Searching indexers…').wait_for()
        page.keyboard.press('Escape')
        page.get_by_role('button',name='Find releases for Quiet Field').click()
        press('All releases')
        dialog.locator('.release-item').wait_for()
        for route in held:
            route.fulfill(json=answer(RIVER))
        page.wait_for_timeout(150)
        assert names()==['720p.WEB'],names()
        page.keyboard.press('Escape')

        # Silence from every indexer is not an empty result. Trying again recovers.
        reply['movies/'+river+'/releases']=answer([],['NewsHarbor','SlowDock'])
        page.get_by_role('button',name='Find releases for Silver River').click()
        press('All releases')
        dialog.get_by_text('No indexer answered').wait_for()
        assert not dialog.get_by_text('No releases found').count()
        reply['movies/'+river+'/releases']=answer([])
        press('Try again')
        dialog.get_by_text('No releases found').wait_for()
        reply['movies/'+river+'/releases']=answer(RIVER)
        press('Refresh releases')
        dialog.locator('.release-item').first.wait_for()
        # Typing keeps the current results until the new search is sent.
        press('Edit search')
        dialog.get_by_label('Release name').fill('Silver River REMUX')
        assert len(names())==5
        dialog.get_by_text('for “Silver River 2022”').wait_for()
        press('Close releases')

        # A caller that does not know about an existing file still gets a new copy offered.
        reply['movies/'+river+'/redownload']=reply['movies/'+river+'/search']
        reply['movies/'+river+'/search']='conflict'
        page.get_by_role('button',name='Find releases for Silver River').click()
        dialog.get_by_text('Your existing file stays in place.',exact=False).wait_for()
    finally:
        page.unroute('**/api/v1/**',mock)
        page.emulate_media(color_scheme=None)
        page.set_viewport_size(original)
