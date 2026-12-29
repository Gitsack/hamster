import re

from browser_helpers import check_width
from browser_checks.artwork import png

def check_reader(page):
    from urllib.parse import urlsplit

    original=page.viewport_size
    series='00000000-0000-0000-0000-0000000000a1'
    ids=['00000000-0000-0000-0000-0000000000b'+str(n) for n in (1,2,3)]
    files=['00000000-0000-0000-0000-0000000000c'+str(n) for n in (1,2)]
    def book(n,path):
        file=path and dict(id=files[n],path=path)
        return dict(id=ids[n],kind='manga',title='Tide Runner '+str(n+1),authorId=series,authorName='Tide Runner',
                    hasFile=bool(path),requested=not path,file=file,bookFile=file)
    books=[book(0,'Tide Runner 1.cbz'),book(1,'Tide Runner 2.mobi'),book(2,None)]
    total=6
    asked=[]
    marks={}
    broken={4}
    def mock(route):
        path=urlsplit(route.request.url).path.removeprefix('/api/v1/')
        if path=='capabilities':
            return route.fulfill(json=dict(writable=True,jobs=False,media=['books']))
        if path=='books':
            return route.fulfill(json=books)
        if path=='authors':
            return route.fulfill(json=[dict(id=series,kind='manga',name='Tide Runner',ownedBookCount=2)])
        if path=='authors/'+series:
            return route.fulfill(json=dict(id=series,kind='manga',name='Tide Runner',ownedBookCount=2,books=books))
        if path.startswith('books/'):
            return route.fulfill(json=books[ids.index(path.split('/')[1])])
        if path=='user/resume':
            if route.request.method=='GET':
                return route.fulfill(json=[dict(id=files[0],kind='book',item=ids[0],title='Tide Runner 1',
                    section='books',at='2999-01-01T00:00:00Z',start=start,transcode=False)
                    for start in marks.values() if start])
            mark=route.request.post_data_json
            assert (mark['kind'],mark['id'],mark['transcode'])==('book',files[0],False),mark
            marks[mark['id']]=mark['start']
            return route.fulfill(status=204)
        if path=='playback/book/'+files[0]+'/pages':
            return route.fulfill(json=dict(pages=total))
        if path.startswith('playback/book/'+files[0]+'/pages/'):
            number=int(path.split('/')[-1])
            asked.append(number)
            if number in broken:
                return route.abort()
            return route.fulfill(content_type='image/png',body=png(200,300))
        if path.startswith('playback/artwork/'):
            return route.fulfill(content_type='image/png',body=png(20,30))
        return route.fallback()

    page.route('**/api/v1/**',mock)
    reader=page.locator('dialog.reader')
    stage=reader.locator('.reader-stage')
    def at(number):
        reader.locator('.reader-pages').get_by_text(f'{number} / {total}',exact=True).wait_for()
    def shown(number):
        page.wait_for_function("""alt => [...document.querySelectorAll('.reader-page img')].some(i =>
            i.alt === alt && i.complete && i.naturalWidth)""",arg=f'Page {number} of {total}')
    def tap(where):
        box=stage.bounding_box()
        page.mouse.click(box['x']+box['width']*where,box['y']+box['height']/2)
    def saved(start):
        for _ in range(50):
            if marks.get(files[0])==start: return
            page.wait_for_timeout(50)
        raise AssertionError((marks,start))
    try:
        page.set_viewport_size(dict(width=390,height=844))
        page.goto('http://127.0.0.1:43337/?qa=reader#/authors/'+series)
        rows=page.locator('dialog .related li')
        rows.nth(2).wait_for()
        # Neither a MOBI file nor a missing volume offers the reader.
        assert page.get_by_role('button',name=re.compile('^(Read|Continue) Tide')).count()==1
        check_width(page)
        page.get_by_role('button',name='Read Tide Runner 1',exact=True).click()
        at(1)
        shown(1)
        # The next two pages load ahead and no more.
        page.wait_for_timeout(200)
        assert set(asked)=={1,2,3},asked
        assert reader.evaluate('d => d.scrollWidth <= d.clientWidth')
        # Manga runs right to left: the left side of the screen goes on.
        tap(.1)
        at(2)
        shown(2)
        saved(2)
        tap(.9)
        at(1)
        page.keyboard.press('ArrowLeft')
        at(2)
        # The middle hides the controls. Tab brings them back.
        tap(.5)
        assert not reader.locator('.reader-bar').count()
        page.keyboard.press('Tab')
        at(2)
        page.keyboard.press('ArrowLeft')
        at(3)
        page.keyboard.press('ArrowLeft')
        reader.get_by_text('Page 4 could not be loaded.').wait_for()
        broken.clear()
        reader.get_by_role('button',name='Retry').click()
        shown(4)
        saved(4)
        # Leaving returns to the series, which now knows the page.
        page.keyboard.press('Escape')
        reader.wait_for(state='detached')
        assert page.url.endswith('#/authors/'+series),page.url
        page.get_by_role('button',name='Continue Tide Runner 1 at page 4').click()
        at(4)
        page.go_back()
        reader.wait_for(state='detached')
        for width in (390,320):
            page.set_viewport_size(dict(width=width,height=844))
            page.goto('http://127.0.0.1:43337/?qa=reader-phone#/books/'+ids[0])
            page.get_by_role('button',name='Continue Tide Runner 1 at page 4').wait_for()
            edges=page.locator('.detail-controls :is(button,a)').evaluate_all('all => all.map(e => e.getBoundingClientRect().right)')
            assert edges and max(edges)<=width,(width,edges)

        # The address opens the reader, and closing it leaves the book's details.
        page.set_viewport_size(dict(width=1440,height=900))
        page.goto('http://127.0.0.1:43337/?qa=reader-link#/books/'+ids[0]+'?read')
        at(4)
        shown(4)
        height=stage.evaluate('e => e.clientHeight')
        assert stage.locator('img').evaluate('i => i.getBoundingClientRect().height')<=height
        reader.get_by_role('button',name='Reading options').click()
        reader.get_by_role('button',name='Width',exact=True).click()
        assert stage.locator('img').evaluate('i => i.getBoundingClientRect().height')>height
        reader.get_by_role('button',name='Left to right').click()
        stage.focus()
        page.keyboard.press('ArrowRight')
        at(5)
        # A vertical strip keeps the place and follows the scroll position.
        reader.get_by_role('button',name='Vertical strip').click()
        shown(5)
        at(5)
        assert not reader.get_by_role('group',name='Direction').count()
        stage.evaluate('e => e.scrollTo(0, 0)')
        at(1)
        saved(0)
        stage.evaluate('e => e.scrollTo(0, e.children[2].offsetTop)')
        at(3)
        saved(3)
        # The last page finishes the book.
        stage.evaluate('e => e.scrollTo(0, e.scrollHeight)')
        at(6)
        saved(0)
        page.reload()
        at(1)
        assert stage.evaluate("e => e.classList.contains('strip')")
        reader.get_by_role('button',name='Close reader').click()
        reader.wait_for(state='detached')
        assert page.url.endswith('#/books/'+ids[0]),page.url
        page.locator('dialog .detail-controls').get_by_role('button',name='Read Tide Runner 1').wait_for()

        # The dashboard continues a book on its page.
        marks[files[0]]=3
        page.goto('http://127.0.0.1:43337/?qa=reader-home#/tools/overview')
        page.get_by_role('button',name='Resume Tide Runner 1 at page 3').click()
        at(3)
        page.keyboard.press('Escape')
        page.get_by_role('button',name='Resume Tide Runner 1 at page 3').wait_for()
    finally:
        page.unroute('**/api/v1/**',mock)
        page.set_viewport_size(original)
