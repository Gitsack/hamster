"""Push fails in ways a browser does not announce. The profile says where answers are, and Retry stays."""
from urllib.parse import urlsplit

from browser_checks.request_notices import BASE, SUBSCRIBE, server

# Firefox with its push connection switched off offers all of push and then rejects every call.
# localStorage survives the reloads: 'off' rejects everything, 'unreachable' only a new subscription.
BROWSER = SUBSCRIBE + """;(() => {
    const {getSubscription, subscribe} = PushManager.prototype
    const refuse = () => { throw new DOMException('Error retrieving push subscription.', 'AbortError') }
    PushManager.prototype.getSubscription = async () =>
        localStorage.getItem('push') === 'off' ? refuse() : getSubscription()
    PushManager.prototype.subscribe = async options => localStorage.getItem('push') ? refuse() : subscribe(options)
    Object.defineProperty(Notification, 'permission', {get: () => 'default'})
    Notification.requestPermission = async () => localStorage.getItem('answer') || 'granted'
})()"""
NO_SERVICE = 'This browser can’t reach its push service.'
ANSWERS = 'You always find answers on your dashboard under “Your requests”, and in My requests.'

def check_push_unavailable(page):
    original = page.viewport_size
    state = server()
    state.key = 'BA'
    failing = []
    def handle(route):
        if urlsplit(route.request.url).path.endswith('/me/push') and failing:
            return route.fulfill(status=failing.pop(), json=dict(error='No'))
        state.handle(route)
    page.context.route('**/api/v1/**', handle)
    page.add_init_script(BROWSER)
    section = page.locator('.push-settings')
    turn_on = section.get_by_role('button', name='Turn on for this device')
    retry = section.get_by_role('button', name='Retry')
    answers = section.get_by_text(ANSWERS)
    def visit(name):
        page.goto(BASE + '-' + name + '#/tools/account')
    def push(value):
        page.evaluate("value => value ? localStorage.setItem('push', value) : localStorage.removeItem('push')", value)
    try:
        visit('unavailable')
        turn_on.wait_for()
        assert not answers.count(), 'Nothing has failed yet'

        # Switched off in the browser. This stays so, also after a reload.
        push('off')
        turn_on.click()
        section.get_by_text(NO_SERVICE).wait_for()
        for name in ('off', 'off-again'):
            answers.wait_for()
            assert section.get_by_role('alert').count() == 1, section.inner_text()
            assert 'Error retrieving' not in section.inner_text()
            assert retry.count() == 1 and not turn_on.count()
            visit(name)
            section.get_by_text(NO_SERVICE).wait_for()
        for width in (320, 1280):
            page.set_viewport_size(dict(width=width, height=844))
            for scheme in ('dark', 'light'):
                page.emulate_media(color_scheme=scheme)
                assert page.evaluate('document.documentElement.scrollWidth<=innerWidth'), (width, scheme)
        # Trying again tells the same, and works once the browser does.
        retry.click()
        section.get_by_text(NO_SERVICE).wait_for()
        push(None)
        retry.click()
        turn_on.wait_for()
        assert not answers.count() and not section.get_by_role('alert').count()

        # The links lead to the answers.
        push('off')
        visit('links')
        section.get_by_role('link', name='dashboard').click()
        page.locator('.request-notices').get_by_role('heading', name='Your requests').wait_for()
        page.go_back()
        section.get_by_role('link', name='My requests').click()
        page.get_by_role('heading', name='My requests').wait_for()

        # Offline for a moment: the same button works the next time.
        push('unreachable')
        visit('unreachable')
        turn_on.click()
        section.get_by_role('alert').get_by_text(NO_SERVICE).wait_for()
        answers.wait_for()
        assert state.device is None and not state.pushes
        push(None)
        turn_on.click()
        section.get_by_label('Show titles').wait_for()
        assert not answers.count() and not section.get_by_role('alert').count()
        section.get_by_role('button', name='Turn off').click()
        turn_on.wait_for()

        # The server fails for a moment. That is not the browser's fault.
        failing.append(503)
        visit('server')
        section.get_by_text('Couldn’t check notifications.').wait_for()
        answers.wait_for()
        assert NO_SERVICE not in section.inner_text()
        retry.click()
        turn_on.wait_for()
        assert not answers.count()

        # Refused by the person.
        page.evaluate("localStorage.setItem('answer', 'denied')")
        turn_on.click()
        section.get_by_text('The browser did not allow notifications.').wait_for()
        answers.wait_for()
        assert state.device is None
    finally:
        page.context.unroute('**/api/v1/**', handle)
        page.emulate_media(color_scheme='light')
        page.set_viewport_size(original)

EXPECTED_ERRORS = [('http://127.0.0.1:43337/api/v1/me/push', 503)]
