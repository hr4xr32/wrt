"""Exercise inventory URLs against disposable demo and non-demo installations."""
import json
import os
import re
import shutil
import subprocess
import time
import xml.etree.ElementTree as xml
from contextlib import contextmanager
from html import unescape
from urllib.parse import parse_qs, quote, urlencode, urlsplit

import requests


bind = '127.0.0.1:' + os.getenv('TEST_PORT', '18211')
base = 'http://' + bind
category = '/category/cars'
make = category + '/make/takt'
model = make + '/a-2'
city_name = 'Новый Город + А&Б'
city = category + '/city/' + quote(city_name.lower())
local = city + '/make/takt/a-2'


@contextmanager
def server(demo):
    database = f'takt_landing_{os.getpid()}'
    origin = base if demo else 'https://market.example'
    env = dict(os.environ, DATABASE_URL='postgres:///' + database, BIND=bind,
               DEMO_MODE=str(demo).lower(), PUBLIC_URL=origin, ADMIN_PHONE='70000000001')
    subprocess.run(['createdb', database], check=True)
    try:
        with subprocess.Popen(os.getenv('BINARY', 'target/debug/takt'), env=env) as process:
            try:
                for _ in range(180):
                    assert process.poll() is None, 'Server stopped'
                    try:
                        if requests.get(base + '/health', timeout=2).ok:
                            break
                    except requests.ConnectionError:
                        pass
                    time.sleep(0.5)
                else:
                    raise TimeoutError('Server did not start')
                yield database, origin
            finally:
                process.terminate()
    finally:
        subprocess.run(['dropdb', database], check=True)


def sql(database, statement):
    subprocess.run(['psql', '-Xq', '-v', 'ON_ERROR_STOP=1', database, '-c', statement], check=True)


def get(path, status=200):
    response = requests.get(base + path, timeout=10, allow_redirects=False)
    assert response.status_code == status, (path, response.status_code)
    return response.text


def payload(body):
    return json.loads(re.search(r'id="payload">(.*?)</script>', body)[1])


def check_browser():
    from playwright.sync_api import sync_playwright
    with sync_playwright() as runner:
        browser = runner.chromium.launch(executable_path=os.environ.get('PLAYWRIGHT_CHROMIUM') or (None if os.path.exists(runner.chromium.executable_path) else shutil.which('chromium')), args=['--no-sandbox'])
        page = browser.new_page(viewport={'width': 390, 'height': 844})
        page.set_default_timeout(5000)
        page.goto(base + local)
        assert page.input_value('#finder [name=make]') == 'ТАКТ'
        assert page.input_value('#finder [name=model]') == 'A / 2'
        assert page.input_value('#finder [name=city]') == city_name
        assert page.evaluate('document.body.scrollWidth <= innerWidth')
        page.click('a[rel=next]')
        page.wait_for_selector('#finder')
        assert page.url == base + local + '?offset=24'
        assert page.locator('[data-offer]').count() == 2
        page.select_option('#sort select', 'low')
        page.wait_for_url('**/search?**')
        query = parse_qs(urlsplit(page.url).query)
        assert query['city'] == [city_name] and query['model'] == ['A / 2'] and 'offset' not in query
        browser.close()


for demo in (True, False):
    with server(demo) as (database, origin):
        sql(database, f"""
            INSERT INTO listings(uid,category,title,make,model,city,price,attrs,status,expires,search,make_key,model_key)
            SELECT 1,'cars','A </script> '||num,'ТАКТ','A / 2','{city_name}',1000+num,
                   '{{"Кузов":"Седан"}}','published',now()+interval '1 day','takt a 2','takt','a 2'
            FROM generate_series(1,26) num;
        """)
        urls = [node.text for node in xml.fromstring(get('/sitemap.xml')).findall('.//{*}loc')]
        assert len(urls) == len(set(urls)) <= 50000 and all('?' not in url for url in urls)
        for path in (make, model, city, city + '/make/takt', local):
            assert origin + path in urls
            body = get(path)
            page = payload(body)
            assert page['mode'] == 'search' and page['results']['count'] == 26
            assert body.count('data-offer=') == 24 and 'A </script>' not in body
            assert ('noindex,follow' in body) == demo
            assert f'rel="canonical" href="{origin}{path}"' in unescape(body)
            assert '<h1>' in body and 'og:description' in body
            graph = json.loads(re.search(r'application/ld\+json">(.*?)</script>', body)[1])['@graph']
            assert graph[0]['itemListElement'][-1]['item'] == origin + path
            assert len(graph[1]['itemListElement']) == 24
        offer = '/offer/' + str(page['results']['items'][0]['id'])
        for parent, child in [('/', make), ('/catalog', city), (category, city), (make, model),
                              (model, local), (city, city + '/make/takt'), (offer, model), (offer, city)]:
            assert f'href="{child}"' in unescape(get(parent)), (parent, child)
        params = {'sort': 'low', 'f_Кузов': 'Седан', 'min': '1002'}
        query = urlencode(dict(params, category='moto', city='Омск', make='Ford', model='Test'))
        first = get(local + '?' + query)
        assert 'noindex,follow' in first and f'rel="canonical" href="{origin}{local}"' in unescape(first)
        next_path = re.search(r'<a [^>]*rel="next" href="([^"]+)"', unescape(first))[1]
        assert urlsplit(next_path).path == local
        assert parse_qs(urlsplit(next_path).query) == parse_qs(urlencode(dict(params, offset=24)))
        second = get(next_path)
        assert 'noindex,follow' in second and 'rel="prev"' in second and 'rel="next"' not in second
        page = payload(second)
        assert page['filters'] == dict(params, category='cars', make='ТАКТ', model='A / 2', city=city_name, offset='24')
        assert page['results']['count'] == 25 and [item['price'] for item in page['results']['items']] == [1026]
        api = requests.post(base + '/api/search', json=page['filters'], headers={'X-Takt': '1'}, timeout=10)
        assert api.json() == page['results']
        assert 'noindex,follow' in get('/search')
        assert payload(get(model + '?max=1'))['results'] == {'count': 0, 'items': []}
        get(model + '?offset=-24', 400)
        get(model + '?offset=48', 404)
        get(make + '/missing', 404)
        get(make + '/', 404)
        get(city + '/make/ford', 404)
        if demo and os.getenv('BROWSER_TESTS') == 'true':
            check_browser()
        sql(database, "UPDATE listings SET stock=0 WHERE make_key='takt'")
        get(model, 404)
        assert make not in unescape(get(category)) and make not in get('/sitemap.xml')
        print(f'OK: inventory navigation, metadata, paging, sitemap and visibility (demo={demo})')
