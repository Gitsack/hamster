import json
import os
import re
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

# smoke.mjs picks a free port and points HAMSTER_TMDB_URL here. Answers take a little while, like
# the real service, so a page that fans out lookups keeps them in flight.
tmdb_calls=[]
class Tmdb(BaseHTTPRequestHandler):
    def do_GET(self):
        path=self.path.split('?')[0]
        tmdb_calls.append(path)
        time.sleep(0.15)
        if path.endswith('/watch/providers'):
            body={'results':{}}
        elif re.fullmatch(r'/3/(movie|tv)/\d+',path):
            n=int(path.rsplit('/',1)[1])
            body={'id':n,'title':f'Mock film {n}','name':f'Mock show {n}','overview':'From the mock.',
                  'genres':[],'credits':{'cast':[]},'videos':{'results':[]},'seasons':[]}
        else:
            tv='/tv' in path
            body={'page':1,'total_pages':1,'results':[dict(id=9000+i,vote_average=7,genre_ids=[18],
                  **({'name':f'Mock show {i}','first_air_date':'2024-01-01'} if tv else
                     {'title':f'Mock film {i}','release_date':'2024-01-01'})) for i in range(1,13)]}
        data=json.dumps(body).encode()
        self.send_response(200)
        self.send_header('Content-Type','application/json')
        self.send_header('Content-Length',str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def handle(self):
        try:
            super().handle()
        except (BrokenPipeError,ConnectionResetError):
            pass  # The browser moved on and aborted the lookup.
    def log_message(self,*args):
        pass
tmdb=ThreadingHTTPServer(('127.0.0.1',urlsplit(os.environ['HAMSTER_TMDB_URL']).port),Tmdb)
threading.Thread(target=tmdb.serve_forever,daemon=True).start()

def check_browse_without_rate_limits(page):
    """Normal browsing must never trip Hamster's own limits (HTTP 429)."""
    statuses=[]
    def record(r):
        if '/api/v1/' in r.url:
            statuses.append((r.status,r.url))
    page.on('response',record)
    page.goto('http://127.0.0.1:43337/#/tools/discover/movies')
    page.get_by_role('button',name='Mock film 1 · 2024').first.wait_for()
    for title in ('Mock film 2 · 2024','Mock film 3 · 2024','Mock film 4 · 2024'):
        page.get_by_role('button',name=title).first.click()
        page.locator('dialog[open]').wait_for()
        page.keyboard.press('Escape')
        page.locator('dialog[open]').wait_for(state='detached')
    page.goto('http://127.0.0.1:43337/#/tools/discover/tvshows')
    page.get_by_role('button',name='Mock show 1 · 2024').first.wait_for()
    page.go_back()
    page.get_by_role('button',name='Mock film 1 · 2024').first.wait_for()
    page.wait_for_load_state('networkidle')
    page.remove_listener('response',record)
    assert tmdb_calls,'browse session never reached the TMDB mock'
    limited=[url for status,url in statuses if status==429]
    assert not limited,limited
    # Deterministic burst: a grid of cards asks where to watch a dozen titles at
    # once, more than there are provider slots. Every request must still succeed.
    before=len(tmdb_calls)
    burst=page.evaluate("""() => Promise.all(Array.from({length: 12}, (_, i) =>
        fetch('/api/v1/watch-providers/links?type=movie&tmdbId=' + (9101 + i) + '&title=Burst',
              {credentials: 'same-origin'}).then(r => r.status)))""")
    assert burst==[200]*12,burst
    assert len(tmdb_calls)-before>=12,'burst did not reach the TMDB mock'
    print(f'Browse session: {len(statuses)} API responses, {len(tmdb_calls)} TMDB lookups, '
          f'12 concurrent watch lookups, no 429')
