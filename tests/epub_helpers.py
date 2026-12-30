"""Serves the EPUB fixture in tests/epub from a mocked API, for the browser checks."""
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import unquote, urlsplit

FIXTURE = Path(__file__).parent / 'epub' / 'book'
BOOK = '00000000-0000-0000-0000-0000000000e1'
FILE = '00000000-0000-0000-0000-0000000000f1'
TITLE = 'The Quiet Harbour'
FOLDER = 'OEBPS/text/'

class EpubLibrary:
    """One ebook on disk. `marks` is what the server remembers between devices."""
    def __init__(self, chapters=('cover', 'one harbour', 'hostile', 'notes'), texts=None, **book):
        self.texts = {FOLDER + name + '.xhtml': text for name, text in (texts or {}).items()}
        paths = [FOLDER + name + '.xhtml' for name in chapters]
        find = lambda name: paths.index(FOLDER + name + '.xhtml')
        contents = [
            dict(title=title, chapter=find(name), anchor=anchor, depth=depth)
            for title, name, anchor, depth in [
                ('Cover', 'cover', None, 0), (TITLE, 'one harbour', None, 0),
                ('Evening', 'one harbour', 'evening', 1), ('Storm', 'hostile', None, 0),
                ('Notes', 'notes', None, 0)]
            if FOLDER + name + '.xhtml' in paths]
        self.book = dict(dict(language='en', rtl=False, contents=contents,
            chapters=[dict(path=path, size=len(self.read(path))) for path in paths]), **book)
        self.error = None
        self.marks = []
        self.next = []
        self.saves = 0
        self.cleared = None

    def read(self, path):
        return self.texts.get(path) or (FIXTURE / path).read_text()

    def item(self):
        file = dict(id=FILE, path='Mara Lind/The Quiet Harbour.epub', size=14000, format='EPUB')
        return dict(id=BOOK, kind='book', title=TITLE, authorId=BOOK, authorName='Mara Lind',
                    hasFile=True, requested=False, file=file, bookFile=file)

    def clear(self):
        """What removing the position on another device does."""
        if self.marks:
            now = datetime.now(timezone.utc)
            self.cleared, self.marks = now, []

    def handle(self, route):
        path = unquote(urlsplit(route.request.url).path).removeprefix('/api/v1/')
        root = 'playback/book/' + FILE + '/epub'
        if path == 'capabilities':
            return route.fulfill(json=dict(writable=True, jobs=False, media=['books', 'tv']))
        if path == 'books':
            return route.fulfill(json=[self.item()])
        if path == 'books/' + BOOK:
            return route.fulfill(json=self.item())
        if path == 'user/next':
            return route.fulfill(json=self.next)
        if path == 'user/resume':
            if route.request.method == 'GET':
                return route.fulfill(json=self.marks)
            mark = route.request.post_data_json
            self.saves += 1
            assert (mark['kind'], mark['id'], mark['transcode']) == ('book', FILE, False), mark
            if self.cleared and mark.get('known', self.cleared.isoformat()) != self.cleared.isoformat():
                age = (datetime.now(timezone.utc) - self.cleared).total_seconds() * 1000
                return route.fulfill(status=409, json=dict(error='Cleared', cleared=self.cleared.isoformat(), age=age))
            if not mark['start'] and not mark.get('place'):
                self.clear()
            self.marks = [dict(id=FILE, kind='book', item=BOOK, title=TITLE, subtitle='Mara Lind',
                section='books', at=datetime.now(timezone.utc).isoformat(), transcode=False, start=mark['start'],
                duration=mark['duration'], place=mark['place'])] if mark['start'] else []
            return route.fulfill(status=204)
        if path == root:
            if self.error:
                return route.fulfill(status=422, json=dict(error=self.error))
            return route.fulfill(json=self.book)
        if path.startswith(root + '/text/'):
            return route.fulfill(json=dict(text=self.read(path.removeprefix(root + '/text/'))))
        if path.startswith(root + '/image/'):
            image = FIXTURE / path.removeprefix(root + '/image/')
            if not image.is_file():
                return route.fulfill(content_type='image/svg+xml', body='<svg xmlns="http://www.w3.org/2000/svg"/>')
            return route.fulfill(content_type='image/svg+xml', body=image.read_text())
        if path.startswith('playback/artwork/'):
            return route.fulfill(content_type='image/svg+xml', body=(FIXTURE / 'OEBPS/images/map.svg').read_text())
        return route.fallback()

# The text without spaces whose box lies inside the reading area, in reading order.
VISIBLE = r"""() => {
    const stage = document.querySelector('.reader-text'), box = stage.getBoundingClientRect()
    const walker = document.createTreeWalker(document.querySelector('.reader-flow').shadowRoot, NodeFilter.SHOW_TEXT)
    const range = document.createRange()
    let text = ''
    for (let node; (node = walker.nextNode());) for (let i = 0; i < node.length; i++) {
        range.setStart(node, i); range.setEnd(node, i + 1)
        const r = range.getClientRects()[0]
        if (r && r.width && r.left >= box.left - 1 && r.right <= box.right + 1 && r.top >= box.top - 1 && r.bottom <= box.bottom + 1)
            text += node.data[i]
    }
    return text.replace(/\s/g, '')
}"""

def reader_of(page):
    reader = page.locator('dialog.reader')
    reader.locator('.reader-text[aria-busy=false]').wait_for()
    return reader

def chapter(page, name):
    page.locator(f'.reader-text[aria-busy=false][aria-label="{name}"]').wait_for()
