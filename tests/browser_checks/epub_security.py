from urllib.parse import urlsplit

from epub_helpers import BOOK, FILE, EpubLibrary, chapter, reader_of

def check_epub_security(page):
    """tests/epub/book/OEBPS/text/hostile.xhtml tries to run scripts and to call home."""
    library = EpubLibrary(('hostile', 'notes'))
    asked = []
    def note(request):
        asked.append(request.url)
    page.route('**/api/v1/**', library.handle)
    page.on('request', note)
    frames = len(page.frames)
    try:
        page.goto('http://127.0.0.1:43337/?qa=epub-security#/books/' + BOOK + '?read')
        reader_of(page)
        chapter(page, 'Storm')
        root = page.locator('.reader-flow')
        root.get_by_text('The text of the storm survives.').wait_for()
        for words in ('Hidden words', 'Sign in again', 'A bad link'):
            root.get_by_text(words).wait_for()
        page.wait_for_timeout(500)
        found = root.evaluate("""host => {
            const all = [...host.shadowRoot.querySelectorAll('*')]
            return {
                names: [...new Set(all.map(e => e.localName))],
                attributes: [...new Set(all.flatMap(e => e.getAttributeNames()))],
                sources: all.filter(e => e.localName === 'img').map(e => e.getAttribute('src')),
                links: all.filter(e => e.localName === 'a').map(e => e.getAttribute('href')),
                sheets: host.shadowRoot.adoptedStyleSheets.slice(1)
                    .flatMap(s => [...s.cssRules].map(r => r.cssText)).join(' '),
            }
        }""")
        active = {'script', 'style', 'link', 'meta', 'base', 'iframe', 'object', 'embed', 'form', 'input',
                  'button', 'video', 'audio', 'svg', 'foreignobject'}
        assert not active & set(found['names']), found['names']
        assert set(found['attributes']) <= {'class', 'style', 'src', 'alt', 'draggable'}, found['attributes']
        # Only the picture inside the archive and the inert drawing are left, and no link leads out.
        prefix = '/api/v1/playback/book/' + FILE + '/epub/image/'
        assert found['sources'] and all(s.startswith((prefix, 'data:image/svg+xml,')) for s in found['sources']), found
        assert not found['links'], found['links']
        assert 'url(' not in found['sheets'] and 'position' not in found['sheets'], found['sheets']
        assert 'text-align: center' in found['sheets'] and ':host' not in found['sheets'], found['sheets']
        paragraph = root.locator('p.fancy')
        look = paragraph.evaluate('e => { const s = getComputedStyle(e); return [s.position, s.backgroundImage, s.fontStyle] }')
        assert look == ['static', 'none', 'italic'], look
        address = page.url
        # Neither the text nor the former links do anything.
        paragraph.dispatch_event('click')
        root.get_by_text('a remote one').dispatch_event('click')
        page.wait_for_timeout(200)
        assert page.url == address, page.url
        assert page.evaluate('window.hacked') is None
        assert len(page.frames) == frames
        outside = [url for url in asked if urlsplit(url).scheme in ('http', 'https')
                   and urlsplit(url).netloc != '127.0.0.1:43337']
        assert not outside, outside
        assert not any('logout' in url and '/epub/image/' not in url for url in asked), asked
    finally:
        page.remove_listener('request', note)
        page.unroute('**/api/v1/**', library.handle)
