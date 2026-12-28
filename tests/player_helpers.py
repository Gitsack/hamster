"""Helpers shared by the player checks in browser_checks/."""
import re

def ranged(content_type, body):
    """Serve bytes the way the server does, so the browser can seek."""
    def serve(route):
        match = re.match(r'bytes=(\d+)-(\d*)', route.request.headers.get('range', ''))
        if not match:
            return route.fulfill(content_type=content_type, body=body, headers={'Accept-Ranges': 'bytes'})
        start = int(match[1])
        end = min(int(match[2] or len(body)), len(body) - 1)
        route.fulfill(status=206, content_type=content_type, body=body[start:end + 1], headers={
            'Accept-Ranges': 'bytes', 'Content-Range': f'bytes {start}-{end}/{len(body)}'})
    return serve
