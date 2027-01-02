"""An administrator gives the local network another account while a page is still open for the first one."""
from urllib.parse import urlsplit

from browser_checks.account_switch import Shared, look, settle, visit
from browser_checks.request_notices import uid


class Network(Shared):
    """Nobody signs in here. The session name says which account the network has, as on the server."""
    saved = ()

    def me(self, user):
        return dict(self.users[user], session='local:' + self.users[user]['id'], localAccess=True)

    def answer(self, route, user):
        if route.request.method == 'PUT' and urlsplit(route.request.url).path.endswith('/user/profile'):
            self.saved += ((user, route.request.post_data_json['fullName']),)
            return route.fulfill(json={})
        super().answer(route, user)


def check_lan_account(page):
    page.goto('about:blank')  # This tab would go on asking for the real account.
    for width in (1280, 320):
        for run in (typed_name, open_dialog, coming_back):
            state, broken = Network(), []
            page.context.route('**/api/v1/**', state.handle)
            tab = page.context.new_page()
            tab.set_default_timeout(12000)
            tab.set_viewport_size(dict(width=width, height=900))
            tab.on('pageerror', lambda e: broken.append(str(e)))
            try:
                run(tab, state)
                assert not broken, broken
            except Exception as error:
                raise AssertionError(f'{run.__name__} at {width}') from error
            finally:
                tab.close()
                page.context.unroute('**/api/v1/**', state.handle)


def belongs_to_kim(tab, state):
    """Nothing of Sam is left, also no dialog or cover, and the page works for Kim."""
    tab.get_by_text('kim@example.test').or_(tab.get_by_text('For kim')).filter(visible=True).first.wait_for()
    settle(tab)
    text = tab.locator('body').inner_text()
    assert 'Sam' not in text and 'sam' not in text, text
    assert not tab.locator('dialog[open], [role=dialog], .withheld').count()
    changes = [entry for entry in state.log if entry[0] == 'kim' and not entry[1].startswith('GET')
               and 'push/check' not in entry[1]]
    assert all(entry[2:] == (412,) for entry in changes), changes
    visit(tab, 'after', 'tools/account')
    name = tab.locator('[name=fullName]')
    name.fill('Kim K')
    tab.get_by_role('button', name='Save').first.click()
    tab.wait_for_timeout(200)
    assert state.saved == (('kim', 'Kim K'),), state.saved


def typed_name(tab, state):
    """A name that was typed for Sam is not saved for Kim, now or later."""
    visit(tab, 'typed', 'tools/account')
    tab.locator('[name=fullName]').fill('Sam S')
    state.user = 'kim'
    tab.get_by_role('button', name='Save').first.click()
    belongs_to_kim(tab, state)


def open_dialog(tab, state):
    """A report about a title is not sent as Kim, and its dialog ends with the page of Sam."""
    visit(tab, 'dialog', 'movies/' + uid(102))
    tab.get_by_role('button', name='Report a problem').click()
    form = tab.locator('.report-dialog')
    form.get_by_role('radio').first.check()
    state.user = 'kim'
    form.get_by_role('button', name='Send report').click()
    form.wait_for(state='detached')
    belongs_to_kim(tab, state)


def coming_back(tab, state):
    """The page is Kim's as soon as someone comes back to it."""
    visit(tab, 'back', 'tools/account')
    tab.get_by_text('sam@example.test').filter(visible=True).first.wait_for()
    state.user = 'kim'
    look(tab)
    belongs_to_kim(tab, state)
