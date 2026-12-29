import json
import re

ROOT = 'http://127.0.0.1:43337/'

def check_upcoming(page):
    """Unreleased films are upcoming with a date, not missing, and never ask for a search."""
    def film(n, title, **more):
        return dict(id=f'00000000-0000-4000-8000-00000000e{n:03}', kind='movie', title=title, year=2999,
                    genres=['Drama'], runtime=118, requested=True, monitored=True, hasFile=False,
                    upcoming=False, releaseDate=None, rating=None, addedAt='2026-01-01T00:00:00Z') | more
    dated = film(1, 'Paper Comet', upcoming=True, releaseDate='2999-03-02', rating=7.4)
    films = [dated,
             film(2, 'Second Harbor', upcoming=True),
             film(3, 'Quiet Signal', year=None),
             film(4, 'Glass Orchard', year=2024, releaseDate='2024-05-01', requested=False),
             film(5, 'Early Copy', releaseDate='2999-03-02', hasFile=True)]
    shelf = lambda **more: dict(owned=0, wanted=0, upcoming=0, creators=0) | more
    mocks = {
        'movies': films,
        'movies/' + dated['id']: dated | dict(movieFile=None, backdropUrl=None, status='Post Production'),
        'missing?*': dict(items=[], total=0),
        'missing/search-all': None,
        'dashboard': dict(shelves=dict(movies=shelf(owned=1, wanted=2, upcoming=2), tvshows=shelf(),
                                       albums=shelf(), books=shelf()),
                          recent=[], clients=1, indexers=1, prowlarr=False, stuck=[]),
    }
    def answer(data):
        return lambda route: route.fulfill(content_type='application/json', body=json.dumps(data))
    for path, data in mocks.items():
        page.route('**/api/v1/' + path, answer(data))
    page.route('**/api/v1/capabilities',
               lambda route: route.fulfill(json=dict(route.fetch().json(), writable=True)))
    tabs = page.get_by_role('group', name='Filter library')
    def card(title):
        return page.locator('.library-entry').filter(has_text=title)
    def fits():
        assert page.evaluate('document.body.scrollWidth <= innerWidth'), (page.url, page.viewport_size)

    for theme, width, height in (('light', 1280, 845), ('dark', 390, 844), ('light', 320, 700)):
        page.emulate_media(color_scheme=theme)
        page.set_viewport_size(dict(width=width, height=height))
        for view in ('list', 'grid'):
            page.evaluate("view => localStorage.setItem('view', view)", view)
            page.goto(f'{ROOT}?qa=upcoming-{theme}-{width}-{view}#/movies')
            card('Paper Comet').wait_for()
            assert re.sub(r'\s+', ' ', tabs.inner_text()).startswith('All 5 Available 1')
            for name, count in (('Missing', 2), ('Upcoming', 2), ('Requested', 4)):
                tabs.get_by_role('button', name=f'{name} {count}').wait_for()
            # The date replaces the bare year, and the badge spells the state out.
            assert '2999' in card('Paper Comet').locator('.library-subtitle').inner_text()
            assert 'Mar' in card('Paper Comet').locator('.library-subtitle').inner_text()
            assert card('Second Harbor').locator('.library-subtitle').inner_text().startswith('2999')
            assert page.locator('.library-collection .' + view).count() == 1
            badge = card('Paper Comet').locator('.availability')
            assert badge.inner_text() == 'Upcoming'
            # The word itself is readable, not only announced.
            assert badge.locator('span').bounding_box()['width'] > 40
            art = card('Paper Comet').bounding_box()
            # Some widths hide the score.
            box, score = badge.bounding_box(), card('Paper Comet').locator('.library-score').bounding_box()
            assert box['x'] + box['width'] <= art['x'] + art['width']
            assert not score or score['x'] + score['width'] <= box['x'], (width, score, box)
            assert card('Early Copy').locator('.availability').get_attribute('title') == 'Available'
            assert card('Quiet Signal').locator('.availability').get_attribute('title') == 'Requested'
            fits()

        page.goto(f'{ROOT}?qa=upcoming-{theme}-{width}#/')
        home = page.locator('.home-shelf').filter(has_text='1 movie')
        home.get_by_text('2 wanted').wait_for()
        home.get_by_text('2 upcoming').wait_for()
        fits()

        page.goto(f'{ROOT}?qa=upcoming-{theme}-{width}#/movies/' + dated['id'])
        hero = page.locator('.feature-status .availability')
        hero.wait_for()
        assert re.fullmatch(r'Upcoming · .*Mar.*2999|Upcoming · .*2999.*', hero.inner_text())
        # Searching stays possible on purpose, one step away.
        actions = page.get_by_role('group', name='Library actions')
        assert not actions.locator('> .find-releases').count()
        page.get_by_role('button', name='More actions').click()
        page.locator('.item-tools').get_by_role('button', name='Find releases').wait_for()
        page.keyboard.press('Escape')
        fits()

    page.emulate_media(color_scheme=None)
    page.set_viewport_size(dict(width=1280, height=845))
    page.goto(ROOT + '?qa=upcoming-actions#/movies')
    card('Paper Comet').wait_for()
    assert not page.get_by_label('Find releases for Paper Comet').count()
    assert page.get_by_label('Find releases for Quiet Signal').count() == 1
    tabs.get_by_role('button', name='Missing').click()
    assert page.locator('.movie').count() == 2 and not card('Paper Comet').count()
    tabs.get_by_role('button', name='Upcoming').click()
    assert page.locator('.movie').count() == 2 and card('Paper Comet').count() == 1
    # Selecting only upcoming films leaves nothing to search.
    page.get_by_role('button', name='Select', exact=True).click()
    page.get_by_role('button', name='Select all 2').click()
    find = page.get_by_role('button', name='Find matches')
    assert find.is_disabled() and 'not released yet' in find.get_attribute('title')
    page.get_by_role('button', name='Done selecting').click()
    page.goto(ROOT + '?qa=upcoming-actions#/tools/missing')
    page.get_by_text('Upcoming movies and episodes appear once they are released.').wait_for()
    page.get_by_text('No missing titles found.').wait_for()
